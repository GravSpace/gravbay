//! `RemoteFs` implementation for SFTP.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, FsCapabilities, HostKeyStore, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};
use russh::client::{self, Handle};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::auth::{authenticate, SftpHandler};
use super::convert::to_remote_entry;
use super::stream::{SftpReader, SftpWriter};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_MAX: usize = 3;
const SFTP_REQUEST_TIMEOUT_SECS: u64 = 120;
const SFTP_MAX_CONCURRENT_READS: usize = 8;
const SFTP_MAX_CONCURRENT_WRITES: usize = 8;

fn build_ssh_config() -> client::Config {
    client::Config {
        inactivity_timeout: None,
        keepalive_interval: Some(KEEPALIVE_INTERVAL),
        keepalive_max: KEEPALIVE_MAX,
        nodelay: true,
        ..client::Config::default()
    }
}

fn build_sftp_config() -> russh_sftp::client::Config {
    russh_sftp::client::Config {
        request_timeout_secs: SFTP_REQUEST_TIMEOUT_SECS,
        max_concurrent_reads: SFTP_MAX_CONCURRENT_READS,
        max_concurrent_writes: SFTP_MAX_CONCURRENT_WRITES,
        ..russh_sftp::client::Config::default()
    }
}

/// Active SFTP session implementing [`RemoteFs`].
pub struct SftpClient {
    ssh: Mutex<Handle<SftpHandler>>,
    sftp: Arc<SftpSession>,
    alive: Arc<AtomicBool>,
}

impl SftpClient {
    /// Open an SSH connection, verify the host key, authenticate, and start SFTP.
    pub async fn connect(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
    ) -> CoreResult<Self> {
        let last_host_key_error = Arc::new(Mutex::new(None));
        let alive = Arc::new(AtomicBool::new(true));
        let handler = SftpHandler::new(
            bookmark.host.clone(),
            bookmark.port,
            host_keys,
            Arc::clone(&last_host_key_error),
            Arc::clone(&alive),
        );
        let config = Arc::new(build_ssh_config());
        let addr = (bookmark.host.as_str(), bookmark.port);
        let connect_fut = client::connect(config, addr, handler);
        let mut ssh = tokio::time::timeout(CONNECT_TIMEOUT, connect_fut)
            .await
            .map_err(|_| CoreError::Timeout {
                operation: format!("connect {}:{}", bookmark.host, bookmark.port),
            })?
            .map_err(|err| {
                // Propagate structured TOFU error captured by check_server_key.
                let captured = last_host_key_error
                    .try_lock()
                    .ok()
                    .and_then(|mut guard| guard.take());
                captured.unwrap_or_else(|| CoreError::Connection {
                    message: err.to_string(),
                })
            })?;

        authenticate(&mut ssh, bookmark, secret).await?;

        let channel = ssh
            .channel_open_session()
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("failed to open SSH session channel: {err}"),
            })?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("server refused SFTP subsystem: {err}"),
            })?;
        let sftp = SftpSession::new_with_config(channel.into_stream(), build_sftp_config())
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("failed to initialize SFTP session: {err}"),
            })?;

        Ok(Self {
            ssh: Mutex::new(ssh),
            sftp: Arc::new(sftp),
            alive,
        })
    }

    /// Open an SSH/SFTP session tunneled through an ordered chain of bastion hosts (outermost first).
    pub async fn connect_via_jump_chain(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        hops: &[(&Bookmark, Option<&SecretString>)],
        host_keys: Arc<Mutex<HostKeyStore>>,
    ) -> CoreResult<Self> {
        let config = Arc::new(build_ssh_config());
        let ssh = super::jump::connect_via_jump_chain(
            bookmark,
            secret,
            hops,
            host_keys,
            config,
            CONNECT_TIMEOUT,
        )
        .await?;
        let channel = ssh
            .channel_open_session()
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("failed to open SSH session channel via jump: {err}"),
            })?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("server refused SFTP subsystem: {err}"),
            })?;
        let sftp = SftpSession::new_with_config(channel.into_stream(), build_sftp_config())
            .await
            .map_err(|err| CoreError::Connection {
                message: format!("failed to initialize SFTP session: {err}"),
            })?;
        Ok(Self {
            ssh: Mutex::new(ssh),
            sftp: Arc::new(sftp),
            alive: Arc::new(AtomicBool::new(true)),
        })
    }

    /// Open an SSH/SFTP session tunneled through another SSH bookmark (`ProxyJump`, `N10`).
    pub async fn connect_via_jump(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        jump_bookmark: &Bookmark,
        jump_secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
    ) -> CoreResult<Self> {
        Self::connect_via_jump_chain(
            bookmark,
            secret,
            &[(jump_bookmark, jump_secret)],
            host_keys,
        )
        .await
    }
}

#[async_trait]
impl RemoteFs for SftpClient {
    fn protocol_name(&self) -> &'static str {
        "SFTP"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: true,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: true,
            supports_rename: true,
            supports_write: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        let resolved = self
            .sftp
            .canonicalize(".")
            .await
            .map_err(|err| map_sftp_err(".", err))?;
        RemotePath::parse(&resolved)
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let entries = self
            .sftp
            .read_dir(path.as_str())
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))?;
        let mut out = Vec::new();
        for item in entries {
            let name = item.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let child_path = path.join(&name)?;
            out.push(to_remote_entry(child_path, name, &item.metadata()));
        }
        Ok(out)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let meta = self
            .sftp
            .metadata(path.as_str())
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))?;
        Ok(to_remote_entry(
            path.clone(),
            path.file_name().to_string(),
            &meta,
        ))
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        self.sftp
            .create_dir(path.as_str())
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        self.sftp
            .rename(from.as_str(), to.as_str())
            .await
            .map_err(|err| map_sftp_err(from.as_str(), err))
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let meta = self
            .sftp
            .symlink_metadata(path.as_str())
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))?;
        if meta.is_dir() && !meta.is_symlink() {
            if recursive {
                for child in self.list(path).await? {
                    Box::pin(self.remove(&child.path, true)).await?;
                }
            }
            self.sftp
                .remove_dir(path.as_str())
                .await
                .map_err(|err| map_sftp_err(path.as_str(), err))
        } else {
            self.sftp
                .remove_file(path.as_str())
                .await
                .map_err(|err| map_sftp_err(path.as_str(), err))
        }
    }

    async fn chmod(&self, path: &RemotePath, permissions: Permissions) -> CoreResult<()> {
        let attrs = FileAttributes {
            permissions: Some(permissions.0 & 0o7777),
            ..FileAttributes::default()
        };
        self.sftp
            .set_metadata(path.as_str(), attrs)
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let mut file = self
            .sftp
            .open(path.as_str())
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        let mut buf = vec![0_u8; len];
        let read = file.read(&mut buf).await?;
        buf.truncate(read);
        Ok(buf)
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        let flags = OpenFlags::CREATE | OpenFlags::WRITE;
        let mut file = self
            .sftp
            .open_with_flags(path.as_str(), flags)
            .await
            .map_err(|err| map_sftp_err(path.as_str(), err))?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        file.write_all(data).await?;
        file.flush().await?;
        Ok(())
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let reader = SftpReader::open(&self.sftp, path.as_str(), offset).await?;
        Ok(Some(Box::new(reader)))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let writer = SftpWriter::open(&self.sftp, path.as_str(), offset, truncate).await?;
        Ok(Some(Box::new(writer)))
    }

    fn is_connected(&self) -> bool {
        if !self.alive.load(Ordering::Acquire) {
            return false;
        }
        self.ssh.try_lock().map(|g| !g.is_closed()).unwrap_or(true)
    }

    async fn close(&self) -> CoreResult<()> {
        self.alive.store(false, Ordering::Release);
        let _ = self.sftp.close().await;
        let _ = self
            .ssh
            .lock()
            .await
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
        Ok(())
    }
}

pub(super) fn map_sftp_err(path: &str, err: russh_sftp::client::error::Error) -> CoreError {
    let text = err.to_string();
    let lower = text.to_lowercase();
    if lower.contains("no such file") || lower.contains("not found") {
        CoreError::NotFound {
            path: path.to_string(),
        }
    } else if lower.contains("permission denied") {
        CoreError::PermissionDenied {
            path: path.to_string(),
        }
    } else {
        CoreError::Connection { message: text }
    }
}

#[cfg(test)]
mod tests {
    use super::{build_sftp_config, build_ssh_config};

    #[test]
    fn ssh_config_enables_keepalive_without_idle_self_drop() {
        let cfg = build_ssh_config();
        assert!(cfg.inactivity_timeout.is_none());
        assert!(cfg.keepalive_interval.is_some());
        assert!(cfg.keepalive_max > 0);
        assert!(cfg.nodelay);
    }

    #[test]
    fn sftp_config_uses_generous_request_timeout_for_slow_links() {
        let cfg = build_sftp_config();
        assert!(cfg.request_timeout_secs >= 120);
        assert!(cfg.max_concurrent_reads > 0 && cfg.max_concurrent_reads <= 8);
        assert!(cfg.max_concurrent_writes > 0 && cfg.max_concurrent_writes <= 8);
    }
}
