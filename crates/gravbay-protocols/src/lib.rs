//! Protocol implementations behind Cargo feature flags.
//!
//! Supported features: `sftp`, `ftp` (FTP + FTPS), `webdav`, `s3` (`aws-sdk-s3`), and `telegram`.

#![deny(missing_docs)]

use std::sync::Arc;

use gravbay_core::{
    Bookmark, CoreError, CoreResult, HostKeyStore, ProtocolKind, RemoteFs, SecretString,
};

pub mod bookmark_io;

#[cfg(feature = "crypto")]
pub mod encrypted_fs;

#[cfg(feature = "crypto")]
pub(crate) mod crypto;

#[cfg(any(feature = "webdav", feature = "googledrive"))]
pub(crate) mod http;

#[cfg(feature = "sftp")]
pub mod sftp;

#[cfg(feature = "ftp")]
pub mod ftp;

#[cfg(feature = "webdav")]
pub mod webdav;

#[cfg(feature = "s3")]
pub mod s3;

#[cfg(feature = "telegram")]
pub mod telegram;

#[cfg(feature = "googledrive")]
pub mod googledrive;

#[cfg(feature = "pool")]
pub mod pool;

#[cfg(feature = "localfs")]
pub mod localfs;

#[cfg(feature = "googledrive")]
fn parse_google_creds(secret: Option<&SecretString>) -> CoreResult<googledrive::GoogleOAuthCredentials> {
    let Some(raw) = secret.map(SecretString::expose_secret).filter(|s| !s.is_empty()) else {
        return Ok(googledrive::GoogleOAuthCredentials::default());
    };
    #[derive(serde::Deserialize)]
    struct Packed {
        #[serde(default)]
        client_secret: Option<String>,
        #[serde(default)]
        refresh_token: Option<String>,
    }
    if let Ok(parsed) = serde_json::from_str::<Packed>(raw) {
        return Ok(googledrive::GoogleOAuthCredentials {
            client_secret: parsed.client_secret.filter(|s| !s.is_empty()).map(SecretString::new),
            refresh_token: parsed.refresh_token.filter(|s| !s.is_empty()).map(SecretString::new),
        });
    }
    Ok(googledrive::GoogleOAuthCredentials {
        client_secret: None,
        refresh_token: Some(SecretString::new(raw.to_string())),
    })
}

/// Connect to a remote bookmark using the matching protocol backend.
pub async fn connect(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<tokio::sync::Mutex<HostKeyStore>>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    connect_with_options(bookmark, secret, host_keys, None, None).await
}

/// Connect with optional SSH `ProxyJump` bastion (`N10`) and single-backend `GBE1` encryption (`N12`).
pub async fn connect_with_options(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<tokio::sync::Mutex<HostKeyStore>>,
    jump: Option<(&Bookmark, Option<&SecretString>)>,
    encryption_passphrase: Option<&SecretString>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    let chain = jump.into_iter().collect::<Vec<_>>();
    connect_with_jump_chain(bookmark, secret, host_keys, &chain, encryption_passphrase).await
}

/// Connect with an ordered multi-hop SSH `ProxyJump` chain (outermost bastion first).
pub async fn connect_with_jump_chain(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<tokio::sync::Mutex<HostKeyStore>>,
    jump_chain: &[(&Bookmark, Option<&SecretString>)],
    encryption_passphrase: Option<&SecretString>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    let base: Arc<dyn RemoteFs> = match bookmark.protocol {
        #[cfg(feature = "sftp")]
        ProtocolKind::Sftp => {
            let client = if jump_chain.is_empty() {
                sftp::SftpClient::connect(bookmark, secret, host_keys).await?
            } else {
                sftp::SftpClient::connect_via_jump_chain(bookmark, secret, jump_chain, host_keys)
                    .await?
            };
            Arc::new(client)
        }
        #[cfg(feature = "ftp")]
        ProtocolKind::Ftp | ProtocolKind::Ftps => {
            let client = ftp::FtpClient::connect(bookmark, secret, host_keys).await?;
            Arc::new(client)
        }
        #[cfg(feature = "webdav")]
        ProtocolKind::WebDav => {
            let client = webdav::WebDavClient::connect(bookmark, secret).await?;
            Arc::new(client)
        }
        #[cfg(feature = "s3")]
        ProtocolKind::S3 => {
            let client = s3::S3Client::connect(bookmark, secret).await?;
            Arc::new(client)
        }
        #[cfg(feature = "telegram")]
        ProtocolKind::Telegram => {
            let client = telegram::TelegramClient::connect(bookmark, secret).await?;
            Arc::new(client)
        }
        #[cfg(feature = "googledrive")]
        ProtocolKind::GoogleDrive => {
            let creds = parse_google_creds(secret)?;
            let client = googledrive::GoogleDriveClient::connect(bookmark, &creds).await?;
            Arc::new(client)
        }
        #[cfg(feature = "localfs")]
        ProtocolKind::Local => {
            let client = localfs::LocalFsClient::connect(bookmark)?;
            Arc::new(client)
        }
        #[allow(unreachable_patterns)]
        _ => {
            return Err(CoreError::Unsupported {
                operation: "connect",
                protocol: bookmark.protocol.display_name(),
            });
        }
    };
    #[cfg(feature = "crypto")]
    if bookmark.encrypt_files
        && !matches!(bookmark.protocol, ProtocolKind::Telegram | ProtocolKind::Local)
    {
        let Some(pass) = encryption_passphrase.filter(|s| !s.expose_secret().is_empty()) else {
            return Err(CoreError::AuthFailed {
                target: bookmark.name.clone(),
                reason: "encryption is enabled but no passphrase is stored in keychain".to_string(),
            });
        };
        return Ok(Arc::new(encrypted_fs::EncryptedRemoteFs::new(
            base,
            pass.clone(),
        )));
    }
    let _ = encryption_passphrase;
    Ok(base)
}
