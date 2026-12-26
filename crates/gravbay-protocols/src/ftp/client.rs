//! FTP and FTPS `RemoteFs` implementation using `suppaftp`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, EntryKind, FsCapabilities, HostKeyStore, Permissions,
    RemoteEntry, RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};
use suppaftp::FtpError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;
use tokio::task::AbortHandle;

use super::parse::{parse_list_line, parse_mlsd_line};
use super::stream::{
    is_disconnect_err, map_ftp_err, map_path_err, open_connection, FtpConn, FtpReader, FtpWriter,
};

const NOOP_INTERVAL: Duration = Duration::from_secs(30);

/// Async FTP/FTPS client with `NOOP` keepalive and dedicated transfer connections.
pub struct FtpClient {
    bookmark: Bookmark,
    secret: Option<SecretString>,
    host_keys: Arc<Mutex<HostKeyStore>>,
    protocol_label: &'static str,
    conn: Arc<Mutex<FtpConn>>,
    alive: Arc<AtomicBool>,
    keepalive: AbortHandle,
}

impl Drop for FtpClient {
    fn drop(&mut self) {
        self.keepalive.abort();
    }
}

impl FtpClient {
    /// Connect and authenticate to an FTP or FTPS bookmark.
    pub async fn connect(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
    ) -> CoreResult<Self> {
        let (conn, protocol_label) =
            open_connection(bookmark, secret, Arc::clone(&host_keys)).await?;
        let conn = Arc::new(Mutex::new(conn));
        let alive = Arc::new(AtomicBool::new(true));
        let keepalive = spawn_noop_keepalive(Arc::clone(&conn), Arc::clone(&alive));

        Ok(Self {
            bookmark: bookmark.clone(),
            secret: secret.cloned(),
            host_keys,
            protocol_label,
            conn,
            alive,
            keepalive,
        })
    }

    fn record_err(&self, err: &FtpError) {
        if is_disconnect_err(err) {
            self.alive.store(false, Ordering::Release);
        }
    }
}

fn spawn_noop_keepalive(conn: Arc<Mutex<FtpConn>>, alive: Arc<AtomicBool>) -> AbortHandle {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(NOOP_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            if !alive.load(Ordering::Acquire) {
                break;
            }
            let Ok(mut guard) = conn.try_lock() else {
                continue;
            };
            let res = match &mut *guard {
                FtpConn::Plain(s) => s.noop().await,
                FtpConn::Tls(s) => s.noop().await,
            };
            if let Err(err) = res {
                if is_disconnect_err(&err) {
                    alive.store(false, Ordering::Release);
                    break;
                }
            }
        }
    })
    .abort_handle()
}

macro_rules! with_ftp {
    ($self:expr, $s:ident => $body:expr) => {{
        let mut guard = $self.conn.lock().await;
        let res = match &mut *guard {
            FtpConn::Plain($s) => $body,
            FtpConn::Tls($s) => $body,
        };
        if let Err(ref err) = res {
            $self.record_err(err);
        }
        res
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
            supports_write: true,
        }
    }

    fn is_connected(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        let pwd = with_ftp!(self, s => s.pwd().await).map_err(map_ftp_err)?;
        RemotePath::parse(&pwd).or_else(|_| Ok(RemotePath::root()))
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let target = Some(path.as_str());
        let (lines, is_mlsd) = with_ftp!(self, s => match s.mlsd(target).await {
            Ok(l) => Ok((l, true)),
            Err(err) if is_disconnect_err(&err) => Err(err),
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
            let _ = s.abort(stream).await;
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
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let reader = FtpReader::open(
            &self.bookmark,
            self.secret.as_ref(),
            Arc::clone(&self.host_keys),
            path.as_str(),
            offset,
        )
        .await?;
        Ok(Some(Box::new(reader)))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let writer = FtpWriter::open(
            &self.bookmark,
            self.secret.as_ref(),
            Arc::clone(&self.host_keys),
            path.as_str(),
            offset,
        )
        .await?;
        Ok(Some(Box::new(writer)))
    }

    async fn close(&self) -> CoreResult<()> {
        self.alive.store(false, Ordering::Release);
        self.keepalive.abort();
        let mut guard = self.conn.lock().await;
        guard.quit().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use suppaftp::types::Response;
    use suppaftp::{FtpError, Status};

    use super::super::stream::{is_disconnect_err, map_path_err};

    #[test]
    fn distinguishes_disconnect_from_permanent_ftp_errors() {
        let drop_err =
            FtpError::UnexpectedResponse(Response::new(Status::NotAvailable, b"421".to_vec()));
        assert!(is_disconnect_err(&drop_err));
        assert!(map_path_err("/a", drop_err).is_transient());

        let rejected = FtpError::UnexpectedResponse(Response::new(
            Status::CommandNotImplemented,
            b"502".to_vec(),
        ));
        assert!(!is_disconnect_err(&rejected));
        assert!(!map_path_err("/a", rejected).is_transient());
    }
}
