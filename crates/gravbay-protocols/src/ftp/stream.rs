//! Dedicated FTP/FTPS connection helper and persistent streaming handles.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, HostKeyStatus, HostKeyStore, ProtocolKind, RemoteReader,
    RemoteWriter, SecretString,
};
use suppaftp::tokio::{
    AsyncFtpStream, AsyncNoTlsStream, AsyncRustlsFtpStream, AsyncRustlsStream, ImplAsyncFtpStream,
    TokioTlsStream, TransferStream,
};
use suppaftp::types::FileType;
use suppaftp::{FtpError, Mode, Status};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::tls::{build_connector, TofuOutcome};

pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) enum FtpConn {
    Plain(AsyncFtpStream),
    Tls(AsyncRustlsFtpStream),
}

impl FtpConn {
    pub(super) async fn quit(&mut self) {
        match self {
            Self::Plain(s) => {
                let _ = s.quit().await;
            }
            Self::Tls(s) => {
                let _ = s.quit().await;
            }
        }
    }
}

enum ActiveTransfer {
    Plain(TransferStream<AsyncNoTlsStream>),
    Tls(TransferStream<AsyncRustlsStream>),
}

impl ActiveTransfer {
    async fn read_into(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf).await,
            Self::Tls(s) => s.read(buf).await,
        }
    }

    async fn write_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.write_all(data).await,
            Self::Tls(s) => s.write_all(data).await,
        }
    }

    async fn finish(self) -> suppaftp::FtpResult<()> {
        match self {
            Self::Plain(s) => s.finish().await,
            Self::Tls(s) => s.finish().await,
        }
    }

    async fn abort_on(self, conn: &mut FtpConn) -> suppaftp::FtpResult<()> {
        match (conn, self) {
            (FtpConn::Plain(c), Self::Plain(s)) => c.abort(s).await,
            (FtpConn::Tls(c), Self::Tls(s)) => c.abort(s).await,
            _ => Ok(()),
        }
    }
}

/// Open a fresh, authenticated passive-binary FTP or FTPS connection with timeout.
pub(super) async fn open_connection(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<(FtpConn, &'static str)> {
    let addr = format!("{}:{}", bookmark.host, bookmark.port);
    let user = if bookmark.username.trim().is_empty() {
        "anonymous"
    } else {
        bookmark.username.trim()
    };
    let pass = secret
        .map(SecretString::expose_secret)
        .unwrap_or("anonymous@gravbay");
    let use_tls = bookmark.protocol == ProtocolKind::Ftps || bookmark.use_tls == Some(true);

    let mut conn = if use_tls {
        let snapshot = host_keys.lock().await.clone();
        let (connector, tofu) = build_connector(&bookmark.host, bookmark.port, snapshot);
        let implicit = bookmark.implicit_tls || bookmark.port == 990;
        let connect_fut = async {
            if implicit {
                AsyncRustlsFtpStream::connect_secure_implicit(&addr, connector, &bookmark.host)
                    .await
            } else {
                let plain = AsyncRustlsFtpStream::connect(&addr).await?;
                plain.into_secure(connector, &bookmark.host).await
            }
        };
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, connect_fut)
            .await
            .map_err(|_| CoreError::Timeout {
                operation: format!("FTPS connect {addr}"),
            })?
            .map_err(|err| map_tls_err(bookmark, err, &tofu))?;
        FtpConn::Tls(stream)
    } else {
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, AsyncFtpStream::connect(&addr))
            .await
            .map_err(|_| CoreError::Timeout {
                operation: format!("FTP connect {addr}"),
            })?
            .map_err(map_ftp_err)?;
        FtpConn::Plain(stream)
    };

    let login_res = tokio::time::timeout(CONNECT_TIMEOUT, async {
        match &mut conn {
            FtpConn::Plain(s) => login_and_configure(s, user, pass).await,
            FtpConn::Tls(s) => login_and_configure(s, user, pass).await,
        }
    })
    .await
    .map_err(|_| CoreError::Timeout {
        operation: format!("FTP login {addr}"),
    })?;

    login_res.map_err(|err| match err {
        FtpError::UnexpectedResponse(resp) if matches!(resp.status, Status::NotLoggedIn) => {
            CoreError::AuthFailed {
                target: bookmark.host.clone(),
                reason: "invalid username or password".to_string(),
            }
        }
        other => map_ftp_err(other),
    })?;

    Ok((conn, if use_tls { "FTPS" } else { "FTP" }))
}

async fn login_and_configure<T>(
    stream: &mut ImplAsyncFtpStream<T>,
    user: &str,
    pass: &str,
) -> suppaftp::FtpResult<()>
where
    T: TokioTlsStream + Send + Sync + 'static,
{
    stream.login(user, pass).await?;
    stream.set_mode(Mode::Passive);
    stream.transfer_type(FileType::Binary).await?;
    Ok(())
}

/// Persistent FTP/FTPS reader using its own dedicated control + data connection.
pub(super) struct FtpReader {
    conn: Option<FtpConn>,
    stream: Option<ActiveTransfer>,
    path: String,
}

impl FtpReader {
    pub(super) async fn open(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
        path: &str,
        offset: u64,
    ) -> CoreResult<Self> {
        let (mut conn, _) = open_connection(bookmark, secret, host_keys).await?;
        let res = match &mut conn {
            FtpConn::Plain(s) => {
                let mut step = Ok(());
                if offset > 0 {
                    step = s.resume_transfer(offset as usize).await;
                }
                match step {
                    Ok(()) => s.retr_as_stream(path).await.map(ActiveTransfer::Plain),
                    Err(err) => Err(err),
                }
            }
            FtpConn::Tls(s) => {
                let mut step = Ok(());
                if offset > 0 {
                    step = s.resume_transfer(offset as usize).await;
                }
                match step {
                    Ok(()) => s.retr_as_stream(path).await.map(ActiveTransfer::Tls),
                    Err(err) => Err(err),
                }
            }
        };
        let stream = match res {
            Ok(s) => s,
            Err(err) => {
                conn.quit().await;
                return Err(map_path_err(path, err));
            }
        };
        Ok(Self {
            conn: Some(conn),
            stream: Some(stream),
            path: path.to_string(),
        })
    }
}

#[async_trait]
impl RemoteReader for FtpReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        let Some(stream) = self.stream.as_mut() else {
            return Ok(Vec::new());
        };
        let mut buf = vec![0_u8; max_len];
        match stream.read_into(&mut buf).await {
            Ok(0) => {
                let mut finish_err = None;
                if let Some(s) = self.stream.take() {
                    if let Err(err) = s.finish().await {
                        finish_err = Some(map_path_err(&self.path, err));
                    }
                }
                if let Some(mut conn) = self.conn.take() {
                    conn.quit().await;
                }
                if let Some(err) = finish_err {
                    return Err(err);
                }
                Ok(Vec::new())
            }
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(err) => {
                let _ = self.stream.take();
                if let Some(mut conn) = self.conn.take() {
                    conn.quit().await;
                }
                Err(CoreError::Connection {
                    message: format!("FTP read error for {}: {err}", self.path),
                })
            }
        }
    }
}

/// Persistent FTP/FTPS writer using its own dedicated control + data connection.
pub(super) struct FtpWriter {
    conn: Option<FtpConn>,
    stream: Option<ActiveTransfer>,
    path: String,
}

impl FtpWriter {
    pub(super) async fn open(
        bookmark: &Bookmark,
        secret: Option<&SecretString>,
        host_keys: Arc<Mutex<HostKeyStore>>,
        path: &str,
        offset: u64,
    ) -> CoreResult<Self> {
        let (mut conn, _) = open_connection(bookmark, secret, host_keys).await?;
        let res = match &mut conn {
            FtpConn::Plain(s) => {
                let mut step = Ok(());
                if offset > 0 {
                    step = s.resume_transfer(offset as usize).await;
                }
                match step {
                    Ok(()) => s.put_with_stream(path).await.map(ActiveTransfer::Plain),
                    Err(err) => Err(err),
                }
            }
            FtpConn::Tls(s) => {
                let mut step = Ok(());
                if offset > 0 {
                    step = s.resume_transfer(offset as usize).await;
                }
                match step {
                    Ok(()) => s.put_with_stream(path).await.map(ActiveTransfer::Tls),
                    Err(err) => Err(err),
                }
            }
        };
        let stream = match res {
            Ok(s) => s,
            Err(err) => {
                conn.quit().await;
                return Err(map_path_err(path, err));
            }
        };
        Ok(Self {
            conn: Some(conn),
            stream: Some(stream),
            path: path.to_string(),
        })
    }
}

#[async_trait]
impl RemoteWriter for FtpWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        if data.is_empty() {
            return Ok(());
        }
        let Some(stream) = self.stream.as_mut() else {
            return Err(CoreError::Connection {
                message: format!("FTP upload stream closed for {}", self.path),
            });
        };
        if let Err(err) = stream.write_bytes(data).await {
            let _ = self.stream.take();
            if let Some(mut conn) = self.conn.take() {
                conn.quit().await;
            }
            return Err(CoreError::Connection {
                message: format!("FTP write error for {}: {err}", self.path),
            });
        }
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        let res = match self.stream.take() {
            Some(s) => s.finish().await.map_err(|e| map_path_err(&self.path, e)),
            None => Ok(()),
        };
        if let Some(mut conn) = self.conn.take() {
            conn.quit().await;
        }
        res
    }

    async fn abort(mut self: Box<Self>) -> CoreResult<()> {
        if let (Some(stream), Some(conn)) = (self.stream.take(), self.conn.as_mut()) {
            let _ = stream.abort_on(conn).await;
        }
        if let Some(mut conn) = self.conn.take() {
            conn.quit().await;
        }
        Ok(())
    }
}

pub(super) fn is_disconnect_err(err: &FtpError) -> bool {
    match err {
        FtpError::ConnectionError(_) | FtpError::DataConnectionAlreadyOpen => true,
        FtpError::UnexpectedResponse(resp) => matches!(
            resp.status,
            Status::NotAvailable | Status::CannotOpenDataConnection | Status::TransferAborted
        ),
        _ => false,
    }
}

fn map_tls_err(bookmark: &Bookmark, err: FtpError, tofu: &TofuOutcome) -> CoreError {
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

pub(super) fn map_ftp_err(err: FtpError) -> CoreError {
    CoreError::Connection {
        message: err.to_string(),
    }
}

pub(super) fn map_path_err(path: &str, err: FtpError) -> CoreError {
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
        FtpError::UnexpectedResponse(resp) if !is_disconnect_err(&err) => {
            CoreError::RemoteRejected {
                status: resp.status.code() as u16,
                path: path.to_string(),
                message: resp.to_string(),
            }
        }
        _ => map_ftp_err(err),
    }
}
