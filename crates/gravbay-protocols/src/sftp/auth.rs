//! SSH host key verification (TOFU) and authentication helpers for SFTP.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gravbay_core::{
    format_sha256_fingerprint, AuthMethod, Bookmark, CoreError, CoreResult, HostKeyStatus,
    HostKeyStore, SecretString,
};
use russh::client::{self, DisconnectReason, Handle};
use russh::keys::{load_secret_key, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use tokio::sync::Mutex;

/// SSH client handler enforcing `known_hosts` verification before session start.
pub struct SftpHandler {
    host: String,
    port: u16,
    host_keys: Arc<Mutex<HostKeyStore>>,
    last_host_key_error: Arc<Mutex<Option<CoreError>>>,
    alive: Arc<AtomicBool>,
}

impl SftpHandler {
    /// Create a handler bound to a single target endpoint.
    #[must_use]
    pub fn new(
        host: String,
        port: u16,
        host_keys: Arc<Mutex<HostKeyStore>>,
        last_host_key_error: Arc<Mutex<Option<CoreError>>>,
        alive: Arc<AtomicBool>,
    ) -> Self {
        Self {
            host,
            port,
            host_keys,
            last_host_key_error,
            alive,
        }
    }
}

impl client::Handler for SftpHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = fingerprint_server_key(server_public_key);
        let status = self
            .host_keys
            .lock()
            .await
            .verify(&self.host, self.port, &fingerprint);

        match status {
            HostKeyStatus::Trusted => Ok(true),
            HostKeyStatus::Unknown { fingerprint } => {
                *self.last_host_key_error.lock().await = Some(CoreError::UnknownHostKey {
                    host: self.host.clone(),
                    port: self.port,
                    fingerprint,
                });
                Ok(false)
            }
            HostKeyStatus::Mismatch { expected, actual } => {
                *self.last_host_key_error.lock().await = Some(CoreError::HostKeyMismatch {
                    host: self.host.clone(),
                    port: self.port,
                    expected,
                    actual,
                });
                Ok(false)
            }
        }
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        self.alive.store(false, Ordering::Release);
        match reason {
            DisconnectReason::ReceivedDisconnect(_) => Ok(()),
            DisconnectReason::Error(err) => Err(err),
        }
    }
}

fn fingerprint_server_key(key: &PublicKeyOrCertificate) -> String {
    let openssh_str = match key {
        PublicKeyOrCertificate::PublicKey { key, .. } => {
            key.to_openssh().unwrap_or_else(|_| format!("{key:?}"))
        }
        PublicKeyOrCertificate::Certificate(cert) => {
            cert.to_openssh().unwrap_or_else(|_| format!("{cert:?}"))
        }
    };
    format_sha256_fingerprint(openssh_str.as_bytes())
}

/// Authenticate an established SSH session according to the bookmark settings.
pub async fn authenticate(
    session: &mut Handle<SftpHandler>,
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
) -> CoreResult<()> {
    match &bookmark.auth {
        AuthMethod::Password => {
            let password = secret.ok_or_else(|| CoreError::AuthFailed {
                target: bookmark.name.clone(),
                reason: "no password stored in OS keychain".to_string(),
            })?;
            let result = session
                .authenticate_password(&bookmark.username, password.expose_secret())
                .await
                .map_err(|err| CoreError::AuthFailed {
                    target: bookmark.name.clone(),
                    reason: err.to_string(),
                })?;
            ensure_accepted(result.success(), &bookmark.name, "password rejected")
        }
        AuthMethod::SshKey { key_path } => {
            let passphrase = secret.map(SecretString::expose_secret);
            let key_pair =
                load_secret_key(key_path, passphrase).map_err(|err| CoreError::AuthFailed {
                    target: bookmark.name.clone(),
                    reason: format!("failed to load SSH key {}: {err}", key_path.display()),
                })?;
            let hash_alg = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            let result = session
                .authenticate_publickey(
                    &bookmark.username,
                    PrivateKeyWithHashAlg::new(Arc::new(key_pair), hash_alg),
                )
                .await
                .map_err(|err| CoreError::AuthFailed {
                    target: bookmark.name.clone(),
                    reason: err.to_string(),
                })?;
            ensure_accepted(result.success(), &bookmark.name, "SSH key rejected")
        }
        AuthMethod::SshAgent => authenticate_via_agent(session, bookmark).await,
        AuthMethod::S3AccessKey { .. }
        | AuthMethod::Telegram { .. }
        | AuthMethod::GoogleDrive { .. } => {
            Err(CoreError::AuthFailed {
                target: bookmark.name.clone(),
                reason: "selected auth method cannot be used for SFTP".to_string(),
            })
        }
    }
}

async fn authenticate_via_agent(
    session: &mut Handle<SftpHandler>,
    bookmark: &Bookmark,
) -> CoreResult<()> {
    use russh::keys::agent::client::AgentClient;
    use russh::keys::agent::AgentIdentity;

    #[cfg(windows)]
    let mut agent = match AgentClient::connect_pageant().await {
        Ok(client) => client.dynamic(),
        Err(_) => {
            let pipe = std::env::var_os("SSH_AUTH_SOCK")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| std::ffi::OsString::from(r"\\.\pipe\openssh-ssh-agent"));
            AgentClient::connect_named_pipe(pipe)
                .await
                .map(AgentClient::dynamic)
                .map_err(|err| CoreError::AuthFailed {
                    target: bookmark.name.clone(),
                    reason: format!("no SSH agent available (Pageant / OpenSSH): {err}"),
                })?
        }
    };
    #[cfg(not(windows))]
    let mut agent = AgentClient::connect_env()
        .await
        .map_err(|err| CoreError::AuthFailed {
            target: bookmark.name.clone(),
            reason: format!("no SSH agent found via SSH_AUTH_SOCK: {err}"),
        })?;

    let identities = agent
        .request_identities()
        .await
        .map_err(|err| CoreError::AuthFailed {
            target: bookmark.name.clone(),
            reason: format!("failed to list ssh-agent identities: {err}"),
        })?;
    if identities.is_empty() {
        return Err(CoreError::AuthFailed {
            target: bookmark.name.clone(),
            reason: "ssh-agent has no loaded keys (run ssh-add first)".to_string(),
        });
    }

    let rsa_hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();
    for identity in identities {
        let accepted = match identity {
            AgentIdentity::PublicKey { key, .. } => {
                session
                    .authenticate_publickey_with(&bookmark.username, key, rsa_hash, &mut agent)
                    .await
            }
            AgentIdentity::Certificate { certificate, .. } => {
                session
                    .authenticate_certificate_with(
                        &bookmark.username,
                        certificate,
                        rsa_hash,
                        &mut agent,
                    )
                    .await
            }
        };
        if let Ok(res) = accepted {
            if res.success() {
                return Ok(());
            }
        }
    }
    Err(CoreError::AuthFailed {
        target: bookmark.name.clone(),
        reason: "server rejected all keys in ssh-agent".to_string(),
    })
}

fn ensure_accepted(accepted: bool, target: &str, reason: &str) -> CoreResult<()> {
    if accepted {
        Ok(())
    } else {
        Err(CoreError::AuthFailed {
            target: target.to_string(),
            reason: reason.to_string(),
        })
    }
}
