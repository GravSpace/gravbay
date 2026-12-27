//! Streaming reader and chunked resumable writer for Google Drive API v3.

use async_trait::async_trait;
use gravbay_core::{CoreError, CoreResult, RemoteReader, RemoteWriter};

use super::api::map_http_err;

const UPLOAD_CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB (multiple of 256 KiB required by Drive)

pub(super) struct DriveReader {
    pub(super) resp: reqwest::Response,
    pub(super) buf: Vec<u8>,
    pub(super) cursor: usize,
    pub(super) eof: bool,
}

#[async_trait]
impl RemoteReader for DriveReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if self.cursor < self.buf.len() {
            let end = (self.cursor + max_len).min(self.buf.len());
            let out = self.buf[self.cursor..end].to_vec();
            self.cursor = end;
            if self.cursor >= self.buf.len() {
                self.buf.clear();
                self.cursor = 0;
            }
            return Ok(out);
        }
        if self.eof {
            return Ok(Vec::new());
        }
        match self.resp.chunk().await {
            Ok(Some(chunk)) => {
                if chunk.len() <= max_len {
                    Ok(chunk.to_vec())
                } else {
                    self.buf = chunk.to_vec();
                    self.cursor = max_len;
                    Ok(self.buf[..max_len].to_vec())
                }
            }
            Ok(None) => {
                self.eof = true;
                Ok(Vec::new())
            }
            Err(e) => Err(CoreError::Connection {
                message: format!("Google Drive read failed: {e}"),
            }),
        }
    }
}

pub(super) struct DriveWriter {
    pub(super) http: reqwest::Client,
    pub(super) session_url: String,
    pub(super) buf: Vec<u8>,
    pub(super) sent: u64,
    pub(super) total_size: Option<u64>,
}

impl DriveWriter {
    async fn send_range(&mut self, data: &[u8], is_final: bool) -> CoreResult<()> {
        let start = self.sent;
        let end = start + data.len() as u64;
        let total = if is_final {
            end.to_string()
        } else {
            self.total_size
                .map(|t| t.to_string())
                .unwrap_or_else(|| "*".to_string())
        };
        let range = if data.is_empty() && is_final {
            format!("bytes */{end}")
        } else {
            format!("bytes {start}-{}/{total}", end.saturating_sub(1))
        };
        let resp = self
            .http
            .put(&self.session_url)
            .header("Content-Length", data.len().to_string())
            .header("Content-Range", range)
            .body(data.to_vec())
            .send()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Drive upload chunk failed: {e}"),
            })?;
        let status = resp.status();
        let code = status.as_u16();
        if code == 308 || (200..300).contains(&code) {
            self.sent = end;
            Ok(())
        } else {
            let body = resp.text().await.unwrap_or_default();
            Err(map_http_err("upload chunk", status, &body))
        }
    }
}

#[async_trait]
impl RemoteWriter for DriveWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        self.buf.extend_from_slice(data);
        while self.buf.len() >= UPLOAD_CHUNK_SIZE {
            let chunk: Vec<u8> = self.buf.drain(..UPLOAD_CHUNK_SIZE).collect();
            self.send_range(&chunk, false).await?;
        }
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        let tail = std::mem::take(&mut self.buf);
        self.send_range(&tail, true).await
    }

    async fn abort(self: Box<Self>) -> CoreResult<()> {
        let _ = self.http.delete(&self.session_url).send().await;
        Ok(())
    }
}
