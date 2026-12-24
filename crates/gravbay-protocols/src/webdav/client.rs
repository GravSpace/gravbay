//! WebDAV `RemoteFs` implementation using `reqwest` (rustls) and `quick-xml`.

use async_trait::async_trait;
use futures_util::stream;
use gravbay_core::{
    Bookmark, CoreError, CoreResult, FsCapabilities, Permissions, RemoteEntry, RemoteFs,
    RemotePath, RemoteReader, RemoteWriter, SecretString,
};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, RANGE};
use reqwest::{Body, Client, Method, StatusCode};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::propfind::{encode_path, parse_multistatus};

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;

/// Async WebDAV client over HTTPS (or HTTP when `use_tls == Some(false)`).
pub struct WebDavClient {
    http: Client,
    base_url: String,
    auth_header: Option<String>,
}

impl WebDavClient {
    /// Build a WebDAV client from bookmark settings and verify connectivity via `PROPFIND`.
    pub async fn connect(bookmark: &Bookmark, secret: Option<&SecretString>) -> CoreResult<Self> {
        let http = Client::builder()
            .build()
            .map_err(|err| CoreError::Connection {
                message: format!("failed to initialize HTTP client: {err}"),
            })?;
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
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let resp = self
            .request(
                Method::from_bytes(b"PROPFIND").map_err(bad_method)?,
                self.url_for(path),
            )
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPFIND_BODY)
            .send()
            .await
            .map_err(map_reqwest_err)?;
        check_status(path.as_str(), resp.status())?;
        let xml = resp.text().await.map_err(map_reqwest_err)?;
        parse_multistatus(&xml, Some(path))
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let resp = self
            .request(
                Method::from_bytes(b"PROPFIND").map_err(bad_method)?,
                self.url_for(path),
            )
            .header("Depth", "0")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPFIND_BODY)
            .send()
            .await
            .map_err(map_reqwest_err)?;
        check_status(path.as_str(), resp.status())?;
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
        _path: &RemotePath,
        _offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        Ok(None)
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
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
        let req = self
            .request(Method::PUT, self.url_for(path))
            .body(Body::wrap_stream(body_stream));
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

fn map_reqwest_err(err: reqwest::Error) -> CoreError {
    if err.is_timeout() {
        return CoreError::Timeout {
            operation: "WebDAV request".to_string(),
        };
    }
    CoreError::Connection {
        message: err.to_string(),
    }
}

fn check_status(path: &str, status: StatusCode) -> CoreResult<()> {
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
        other => Err(CoreError::Connection {
            message: format!("WebDAV HTTP {other} for {path}"),
        }),
    }
}
