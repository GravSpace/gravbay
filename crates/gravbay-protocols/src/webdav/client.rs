//! WebDAV `RemoteFs` implementation using `reqwest` (rustls) and `quick-xml`.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, FsCapabilities, MultipartResumeState, Permissions,
    RemoteEntry, RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, RANGE};
use reqwest::{Body, Client, Method, StatusCode};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::propfind::{encode_path, parse_multistatus};
use super::reader::WebDavReader;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const H2_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);
const H2_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(10);

fn build_http_client() -> CoreResult<Client> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .tcp_keepalive(TCP_KEEPALIVE)
        .pool_idle_timeout(POOL_IDLE_TIMEOUT)
        .http2_keep_alive_interval(H2_KEEPALIVE_INTERVAL)
        .http2_keep_alive_timeout(H2_KEEPALIVE_TIMEOUT)
        .http2_keep_alive_while_idle(true)
        .build()
        .map_err(|err| CoreError::Connection {
            message: format!("failed to initialize HTTP client: {err}"),
        })
}

/// Async WebDAV client over HTTPS (or HTTP when `use_tls == Some(false)`).
pub struct WebDavClient {
    http: Client,
    base_url: String,
    auth_header: Option<String>,
}

impl WebDavClient {
    /// Build a WebDAV client from bookmark settings and verify connectivity via `PROPFIND`.
    pub async fn connect(bookmark: &Bookmark, secret: Option<&SecretString>) -> CoreResult<Self> {
        let http = build_http_client()?;
        let scheme = if bookmark.tls_enabled() {
            "https"
        } else {
            "http"
        };
        let base_url = format!("{scheme}://{}:{}", bookmark.host.trim(), bookmark.port);
        let auth_header = (!bookmark.username.trim().is_empty()).then(|| {
            use base64::engine::general_purpose::STANDARD;
            use base64::Engine;
            let pass = secret.map(|s| s.expose_secret()).unwrap_or("");
            let token = STANDARD.encode(format!("{}:{pass}", bookmark.username.trim()));
            format!("Basic {token}")
        });

        let client = Self {
            http,
            base_url,
            auth_header,
        };
        let initial = bookmark
            .initial_path
            .as_deref()
            .and_then(|p| RemotePath::parse(p).ok())
            .unwrap_or_else(RemotePath::root);
        let _ = client.stat(&initial).await?;
        Ok(client)
    }

    fn url_for(&self, path: &RemotePath) -> String {
        format!("{}{}", self.base_url, encode_path(path))
    }

    fn request(&self, method: Method, url: String) -> reqwest::RequestBuilder {
        let req = self.http.request(method, url);
        match &self.auth_header {
            Some(val) => req.header(AUTHORIZATION, val),
            None => req,
        }
    }

    async fn send_propfind(
        &self,
        path: &RemotePath,
        depth: &'static str,
    ) -> CoreResult<reqwest::Response> {
        let method = Method::from_bytes(b"PROPFIND").map_err(bad_method)?;
        let url = self.url_for(path);
        for attempt in 0..2 {
            let res = self
                .request(method.clone(), url.clone())
                .header("Depth", depth)
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(PROPFIND_BODY)
                .send()
                .await;
            match res {
                Ok(resp) => {
                    check_status(path.as_str(), resp.status())?;
                    return Ok(resp);
                }
                Err(err) if attempt == 0 && is_stale_socket_err(&err) => continue,
                Err(err) => return Err(map_reqwest_err(err)),
            }
        }
        Err(CoreError::Connection {
            message: format!("WebDAV PROPFIND failed for {}", path.as_str()),
        })
    }
}

struct WebDavWriter {
    tx: Option<mpsc::Sender<Result<Vec<u8>, std::io::Error>>>,
    task: JoinHandle<CoreResult<()>>,
    path: String,
}

#[async_trait]
impl RemoteWriter for WebDavWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        if data.is_empty() {
            return Ok(());
        }
        let tx = self.tx.as_ref().ok_or_else(|| CoreError::Connection {
            message: format!("upload stream already closed for {}", self.path),
        })?;
        tx.send(Ok(data.to_vec()))
            .await
            .map_err(|_| CoreError::Connection {
                message: format!("upload stream terminated early for {}", self.path),
            })
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        drop(self.tx.take());
        self.task.await.map_err(|err| CoreError::Connection {
            message: format!("WebDAV upload task panicked: {err}"),
        })?
    }

    async fn abort(mut self: Box<Self>) -> CoreResult<()> {
        self.task.abort();
        drop(self.tx.take());
        Ok(())
    }
}

#[async_trait]
impl RemoteFs for WebDavClient {
    fn protocol_name(&self) -> &'static str {
        "WebDAV"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: false,
            supports_rename: true,
            supports_write: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let resp = self.send_propfind(path, "1").await?;
        let xml = resp.text().await.map_err(map_reqwest_err)?;
        parse_multistatus(&xml, Some(path))
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let resp = self.send_propfind(path, "0").await?;
        let xml = resp.text().await.map_err(map_reqwest_err)?;
        parse_multistatus(&xml, None)?
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        let resp = self
            .request(
                Method::from_bytes(b"MKCOL").map_err(bad_method)?,
                self.url_for(path),
            )
            .send()
            .await
            .map_err(map_reqwest_err)?;
        check_status(path.as_str(), resp.status())
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let resp = self
            .request(
                Method::from_bytes(b"MOVE").map_err(bad_method)?,
                self.url_for(from),
            )
            .header("Destination", self.url_for(to))
            .header("Overwrite", "T")
            .send()
            .await
            .map_err(map_reqwest_err)?;
        check_status(from.as_str(), resp.status())
    }

    async fn remove(&self, path: &RemotePath, _recursive: bool) -> CoreResult<()> {
        let url = self.url_for(path);
        let resp = self
            .request(Method::DELETE, url.clone())
            .send()
            .await
            .map_err(map_reqwest_err)?;
        let status = resp.status();
        // Strict WebDAV servers require a trailing `/` when deleting collections.
        if !url.ends_with('/')
            && matches!(
                status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::PERMANENT_REDIRECT
                    | StatusCode::METHOD_NOT_ALLOWED
                    | StatusCode::CONFLICT
            )
        {
            let dir_resp = self
                .request(Method::DELETE, format!("{url}/"))
                .send()
                .await
                .map_err(map_reqwest_err)?;
            return check_status(path.as_str(), dir_resp.status());
        }
        check_status(path.as_str(), status)
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "WebDAV",
        })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = offset.saturating_add(len.saturating_sub(1) as u64);
        let resp = self
            .request(Method::GET, self.url_for(path))
            .header(RANGE, format!("bytes={offset}-{end}"))
            .send()
            .await
            .map_err(map_reqwest_err)?;
        let status = resp.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok(Vec::new());
        }
        check_status(path.as_str(), status)?;
        let bytes = resp.bytes().await.map_err(map_reqwest_err)?;
        if status == StatusCode::OK && offset > 0 {
            let start = (offset as usize).min(bytes.len());
            let stop = start.saturating_add(len).min(bytes.len());
            return Ok(bytes[start..stop].to_vec());
        }
        Ok(bytes.to_vec())
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        if offset > 0 {
            return Err(CoreError::Unsupported {
                operation: "offset write",
                protocol: "WebDAV",
            });
        }
        let resp = self
            .request(Method::PUT, self.url_for(path))
            .header(CONTENT_LENGTH, data.len())
            .body(data.to_vec())
            .send()
            .await
            .map_err(map_reqwest_err)?;
        check_status(path.as_str(), resp.status())
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let req = self.request(Method::GET, self.url_for(path));
        let reader = WebDavReader::open(path.as_str(), req, offset).await?;
        Ok(Some(Box::new(reader)))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        self.open_write_sized(path, offset, truncate, None, None)
            .await
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
        _resume: Option<&MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if offset > 0 {
            return Err(CoreError::Unsupported {
                operation: "upload resume",
                protocol: "WebDAV",
            });
        }
        let (tx, rx) = mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
        let body_stream = stream::unfold(rx, |mut rx| async {
            rx.recv().await.map(|item| (item, rx))
        });
        let mut req = self
            .request(Method::PUT, self.url_for(path))
            .body(Body::wrap_stream(body_stream));
        if let Some(len) = total_size {
            req = req.header(CONTENT_LENGTH, len);
        }
        let path_str = path.as_str().to_string();
        let path_err = path_str.clone();
        let task = tokio::spawn(async move {
            let resp = req.send().await.map_err(map_reqwest_err)?;
            check_status(&path_err, resp.status())
        });
        Ok(Some(Box::new(WebDavWriter {
            tx: Some(tx),
            task,
            path: path_str,
        })))
    }

    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}

fn bad_method(err: impl std::fmt::Display) -> CoreError {
    CoreError::Connection {
        message: err.to_string(),
    }
}

fn is_stale_socket_err(err: &reqwest::Error) -> bool {
    err.is_request() || err.is_connect() || err.is_body()
}

pub(super) fn map_reqwest_err(err: reqwest::Error) -> CoreError {
    if err.is_timeout() {
        return CoreError::Timeout {
            operation: "WebDAV request".to_string(),
        };
    }
    CoreError::Connection {
        message: err.to_string(),
    }
}

pub(super) fn check_status(path: &str, status: StatusCode) -> CoreResult<()> {
    if status.is_success() {
        return Ok(());
    }
    match status {
        StatusCode::NOT_FOUND => Err(CoreError::NotFound {
            path: path.to_string(),
        }),
        StatusCode::UNAUTHORIZED => Err(CoreError::AuthFailed {
            target: path.to_string(),
            reason: "HTTP 401 Unauthorized".to_string(),
        }),
        StatusCode::FORBIDDEN => Err(CoreError::PermissionDenied {
            path: path.to_string(),
        }),
        StatusCode::REQUEST_TIMEOUT
        | StatusCode::TOO_MANY_REQUESTS
        | StatusCode::BAD_GATEWAY
        | StatusCode::SERVICE_UNAVAILABLE
        | StatusCode::GATEWAY_TIMEOUT => Err(CoreError::Connection {
            message: format!("WebDAV HTTP {status} for {path}"),
        }),
        other => Err(CoreError::RemoteRejected {
            status: other.as_u16(),
            path: path.to_string(),
            message: other
                .canonical_reason()
                .unwrap_or("request rejected")
                .to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;

    use super::{build_http_client, check_status};

    #[test]
    fn http_client_builds_with_keepalives_and_timeouts() {
        assert!(build_http_client().is_ok());
    }

    #[test]
    fn classifies_transient_vs_permanent_http_statuses() {
        let retryable = [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ];
        for s in retryable {
            let Err(err) = check_status("/a", s) else {
                panic!("expected {s} to fail");
            };
            assert!(err.is_transient(), "expected {s} to be transient");
        }
        let permanent = [
            StatusCode::BAD_REQUEST,
            StatusCode::METHOD_NOT_ALLOWED,
            StatusCode::CONFLICT,
            StatusCode::LENGTH_REQUIRED,
            StatusCode::PRECONDITION_FAILED,
            StatusCode::LOCKED,
        ];
        for s in permanent {
            let Err(err) = check_status("/a", s) else {
                panic!("expected {s} to fail");
            };
            assert!(!err.is_transient(), "expected {s} to be permanent");
        }
    }
}
