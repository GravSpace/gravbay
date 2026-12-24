//! FTP and FTPS `RemoteFs` implementation using `suppaftp`.

use std::sync::Arc;

use async_trait::async_trait;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, EntryKind, FsCapabilities, HostKeyStatus, HostKeyStore,
    Permissions, ProtocolKind, RemoteEntry, RemoteFs, RemotePath, RemoteReader, RemoteWriter,
    SecretString,
};
use suppaftp::tokio::{AsyncFtpStream, AsyncRustlsFtpStream};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Mode, Status};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::parse::{parse_list_line, parse_mlsd_line};
use super::tls::build_connector;

enum FtpConn {
    Plain(AsyncFtpStream),
    Tls(AsyncRustlsFtpStream),
}

/// Async FTP/FTPS client supporting passive binary mode and offset resume.
pub struct FtpClient {
    protocol_label: &'static str,
    conn: Mutex<FtpConn>,
}

impl FtpClient {
    /// Connect and authenticate to an FTP or FTPS bookmark.
    pub async fn connect(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
    ) -> CoreResult<Self> {
        let addr = format!("{}:{}", bookmark.host, bookmark.port);
        let user = if bookmark.username.trim().is_empty() {
            "anonymous"
        } else {
            bookmark.username.trim()
        };
        let pass = secret
            .map(|s| s.expose_secret())
            .unwrap_or("anonymous@gravbay");

        let use_tls = bookmark.protocol == ProtocolKind::Ftps || bookmark.use_tls == Some(true);
        let mut conn = if use_tls {
            let snapshot = host_keys.lock().await.clone();
            let (connector, tofu) = build_connector(&bookmark.host, bookmark.port, snapshot);
            let implicit = bookmark.implicit_tls || bookmark.port == 990;
            let res = if implicit {
                AsyncRustlsFtpStream::connect_secure_implicit(&addr, connector, &bookmark.host)
                    .await
            } else {
                match AsyncRustlsFtpStream::connect(&addr).await {
                    Ok(plain) => plain.into_secure(connector, &bookmark.host).await,
                    Err(err) => Err(err),
                }
            };
            let stream = match res {
                Ok(s) => s,
                Err(err) => return Err(map_tls_err(bookmark, err, &tofu)),
            };
            FtpConn::Tls(stream)
        } else {
            let stream = AsyncFtpStream::connect(&addr).await.map_err(map_ftp_err)?;
            FtpConn::Plain(stream)
        };

        let result = match &mut conn {
            FtpConn::Plain(s) => login_and_configure(s, user, pass).await,
            FtpConn::Tls(s) => login_and_configure(s, user, pass).await,
        };
        result.map_err(|err| match err {
            FtpError::UnexpectedResponse(resp) if matches!(resp.status, Status::NotLoggedIn) => {
                CoreError::AuthFailed {
                    target: bookmark.host.clone(),
                    reason: "invalid username or password".to_string(),
                }
            }
            other => map_ftp_err(other),
        })?;

        Ok(Self {
            protocol_label: if use_tls { "FTPS" } else { "FTP" },
            conn: Mutex::new(conn),
        })
    }
}

async fn login_and_configure<T>(
    stream: &mut suppaftp::tokio::ImplAsyncFtpStream<T>,
    user: &str,
    pass: &str,
) -> suppaftp::FtpResult<()>
where
    T: suppaftp::tokio::TokioTlsStream + Send + Sync + 'static,
{
    stream.login(user, pass).await?;
    stream.set_mode(Mode::Passive);
    stream.transfer_type(FileType::Binary).await?;
    Ok(())
}

macro_rules! with_ftp {
    ($self:expr, $s:ident => $body:expr) => {{
        let mut guard = $self.conn.lock().await;
        match &mut *guard {
            FtpConn::Plain($s) => $body,
            FtpConn::Tls($s) => $body,
        }
    }};
}

#[async_trait]
impl RemoteFs for FtpClient {
    fn protocol_name(&self) -> &'static str {
        self.protocol_label
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: true,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: true,
            supports_rename: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        let pwd = with_ftp!(self, s => s.pwd().await).map_err(map_ftp_err)?;
        RemotePath::parse(&pwd).or_else(|_| Ok(RemotePath::root()))
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let target = Some(path.as_str());
        let (lines, is_mlsd) = with_ftp!(self, s => match s.mlsd(target).await {
            Ok(l) => Ok((l, true)),
            Err(_) => s.list(target).await.map(|l| (l, false)),
        })
        .map_err(|e| map_path_err(path.as_str(), e))?;

        let entries = lines
            .into_iter()
            .filter_map(|line| {
                if is_mlsd {
                    parse_mlsd_line(path, &line)
                } else {
                    parse_list_line(path, &line)
                }
            })
            .collect();
        Ok(entries)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        if path.as_str() == "/" {
            return Ok(RemoteEntry {
                path: RemotePath::root(),
                name: "/".to_string(),
                kind: EntryKind::Directory,
                size: None,
                modified: None,
                permissions: None,
                owner: None,
            });
        }
        let parent = path.parent().unwrap_or_else(RemotePath::root);
        let name = path.file_name();
        let entries = self.list(&parent).await?;
        entries
            .into_iter()
            .find(|e| e.name == name)
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        with_ftp!(self, s => s.mkdir(path.as_str()).await)
            .map_err(|e| map_path_err(path.as_str(), e))
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        with_ftp!(self, s => s.rename(from.as_str(), to.as_str()).await)
            .map_err(|e| map_path_err(from.as_str(), e))
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let entry = self.stat(path).await?;
        if entry.is_dir() {
            if recursive {
                for child in self.list(path).await? {
                    Box::pin(self.remove(&child.path, true)).await?;
                }
            }
            with_ftp!(self, s => s.rmdir(path.as_str()).await)
                .map_err(|e| map_path_err(path.as_str(), e))
        } else {
            with_ftp!(self, s => s.rm(path.as_str()).await)
                .map_err(|e| map_path_err(path.as_str(), e))
        }
    }

    async fn chmod(&self, path: &RemotePath, permissions: Permissions) -> CoreResult<()> {
        let cmd = format!("CHMOD {:04o} {}", permissions.0 & 0o7777, path.as_str());
        with_ftp!(self, s => s.site(cmd).await)
            .map(|_| ())
            .map_err(|e| map_path_err(path.as_str(), e))
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let mut buf = vec![0_u8; len];
        let read = with_ftp!(self, s => async {
            if offset > 0 {
                s.resume_transfer(offset as usize).await?;
            }
            let mut stream = s.retr_as_stream(path.as_str()).await?;
            let n = stream.read(&mut buf).await.map_err(FtpError::ConnectionError)?;
            drop(stream);
            Ok::<_, FtpError>(n)
        }.await)
        .map_err(|e| map_path_err(path.as_str(), e))?;
        buf.truncate(read);
        Ok(buf)
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        with_ftp!(self, s => async {
            if offset > 0 {
                s.resume_transfer(offset as usize).await?;
            }
            let mut stream = s.put_with_stream(path.as_str()).await?;
            if !data.is_empty() {
                stream.write_all(data).await.map_err(FtpError::ConnectionError)?;
            }
            stream.finish().await
        }.await)
        .map_err(|e| map_path_err(path.as_str(), e))
    }

    async fn open_read(
        &self,
        _path: &RemotePath,
        _offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        // shortcut: uses per-chunk REST+RETR instead of holding control mutex across await; upgrade to dedicated FtpReader if FTP throughput becomes a bottleneck.
        Ok(None)
    }

    async fn open_write(
        &self,
        _path: &RemotePath,
        _offset: u64,
        _truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        // shortcut: uses per-chunk REST+STOR; upgrade to persistent TransferStream writer when pipelining FTP uploads.
        Ok(None)
    }

    async fn close(&self) -> CoreResult<()> {
        let _ = with_ftp!(self, s => s.quit().await);
        Ok(())
    }
}

fn map_tls_err(bookmark: &Bookmark, err: FtpError, tofu: &super::tls::TofuOutcome) -> CoreError {
    if let Ok(mut guard) = tofu.lock() {
        match guard.take() {
            Some(HostKeyStatus::Unknown { fingerprint }) => {
                return CoreError::UnknownHostKey {
                    host: bookmark.host.clone(),
                    port: bookmark.port,
                    fingerprint,
                };
            }
            Some(HostKeyStatus::Mismatch { expected, actual }) => {
                return CoreError::HostKeyMismatch {
                    host: bookmark.host.clone(),
                    port: bookmark.port,
                    expected,
                    actual,
                };
            }
            _ => {}
        }
    }
    map_ftp_err(err)
}

fn map_ftp_err(err: FtpError) -> CoreError {
    CoreError::Connection {
        message: err.to_string(),
    }
}

fn map_path_err(path: &str, err: FtpError) -> CoreError {
    match &err {
        FtpError::UnexpectedResponse(resp) if resp.status == Status::FileUnavailable => {
            CoreError::NotFound {
                path: path.to_string(),
            }
        }
        FtpError::UnexpectedResponse(resp) if resp.status == Status::NotLoggedIn => {
            CoreError::PermissionDenied {
                path: path.to_string(),
            }
        }
        _ => map_ftp_err(err),
    }
}
