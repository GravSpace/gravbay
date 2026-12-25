//! Streaming WebDAV reader backed by a single HTTP `GET` response.

use std::pin::Pin;

use async_trait::async_trait;
use futures_util::{Stream, StreamExt};
use gravbay_core::{CoreResult, RemoteReader};
use reqwest::header::RANGE;
use reqwest::{RequestBuilder, StatusCode};

use super::client::{check_status, map_reqwest_err};

type ByteStream = Pin<Box<dyn Stream<Item = reqwest::Result<Vec<u8>>> + Send>>;

/// Sequential WebDAV reader avoiding per-chunk `Range` HTTP round-trips and full-file RAM buffering.
pub(super) struct WebDavReader {
    stream: Option<ByteStream>,
    pending: Vec<u8>,
    cursor: usize,
    skip_remaining: u64,
}

impl WebDavReader {
    /// Open a streaming download starting at `offset` (omits `Range` header when `offset == 0`).
    pub(super) async fn open(path: &str, mut req: RequestBuilder, offset: u64) -> CoreResult<Self> {
        if offset > 0 {
            req = req.header(RANGE, format!("bytes={offset}-"));
        }
        let resp = req.send().await.map_err(map_reqwest_err)?;
        let status = resp.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok(Self {
                stream: None,
                pending: Vec::new(),
                cursor: 0,
                skip_remaining: 0,
            });
        }
        check_status(path, status)?;
        // If server ignored `Range` and replied `200 OK`, discard the prefix streamingly.
        let skip_remaining = if status == StatusCode::OK && offset > 0 {
            offset
        } else {
            0
        };
        let stream = Box::pin(resp.bytes_stream().map(|res| res.map(|b| b.to_vec())));
        Ok(Self {
            stream: Some(stream),
            pending: Vec::new(),
            cursor: 0,
            skip_remaining,
        })
    }
}

#[async_trait]
impl RemoteReader for WebDavReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        while self.cursor >= self.pending.len() {
            let Some(stream) = self.stream.as_mut() else {
                return Ok(Vec::new());
            };
            match stream.next().await {
                Some(Ok(chunk)) => {
                    if self.skip_remaining > 0 {
                        let drop_n = self.skip_remaining.min(chunk.len() as u64) as usize;
                        self.skip_remaining -= drop_n as u64;
                        if drop_n >= chunk.len() {
                            continue;
                        }
                        self.pending = chunk[drop_n..].to_vec();
                    } else if chunk.len() <= max_len {
                        return Ok(chunk);
                    } else {
                        self.pending = chunk;
                    }
                    self.cursor = 0;
                }
                Some(Err(err)) => {
                    self.stream = None;
                    return Err(map_reqwest_err(err));
                }
                None => {
                    self.stream = None;
                    return Ok(Vec::new());
                }
            }
        }
        let end = (self.cursor + max_len).min(self.pending.len());
        let out = if self.cursor == 0 && end == self.pending.len() {
            std::mem::take(&mut self.pending)
        } else {
            let slice = self.pending[self.cursor..end].to_vec();
            self.cursor = end;
            if self.cursor >= self.pending.len() {
                self.pending.clear();
                self.cursor = 0;
            }
            slice
        };
        Ok(out)
    }
}
