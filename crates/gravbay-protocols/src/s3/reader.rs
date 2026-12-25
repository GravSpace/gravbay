//! Streaming S3 object reader using a single `GetObject` request.

use async_trait::async_trait;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client;
use gravbay_core::{CoreError, CoreResult, RemotePath, RemoteReader};

use super::error::{is_invalid_range, map_s3_err};
use super::keys::path_to_key;

/// Sequential S3 reader that avoids per-chunk HTTP `Range` requests and handles EOF cleanly.
pub struct S3Reader {
    stream: Option<ByteStream>,
    buffer: Vec<u8>,
    cursor: usize,
}

impl S3Reader {
    /// Open a streaming reader for `path` starting at `offset`.
    ///
    /// When `offset == 0`, no `Range` header is sent so empty and small objects succeed in one call.
    pub async fn open(
        client: &Client,
        bucket: &str,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Self> {
        let mut req = client.get_object().bucket(bucket).key(path_to_key(path));
        if offset > 0 {
            req = req.range(format!("bytes={offset}-"));
        }
        match req.send().await {
            Ok(resp) => Ok(Self {
                stream: Some(resp.body),
                buffer: Vec::new(),
                cursor: 0,
            }),
            Err(err) if offset > 0 && is_invalid_range(&err) => Ok(Self {
                stream: None,
                buffer: Vec::new(),
                cursor: 0,
            }),
            Err(err) => Err(map_s3_err(path.as_str(), err)),
        }
    }
}

#[async_trait]
impl RemoteReader for S3Reader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        while self.cursor >= self.buffer.len() {
            let Some(stream) = self.stream.as_mut() else {
                return Ok(Vec::new());
            };
            match stream.try_next().await {
                Ok(Some(chunk)) => {
                    // Fast path: return directly without staging in `self.buffer`.
                    if chunk.len() <= max_len {
                        return Ok(chunk.to_vec());
                    }
                    self.buffer.clear();
                    self.buffer.extend_from_slice(&chunk);
                    self.cursor = 0;
                }
                Ok(None) => {
                    self.stream = None;
                    return Ok(Vec::new());
                }
                Err(err) => {
                    self.stream = None;
                    return Err(CoreError::Connection {
                        message: format!("S3 stream read failed: {err}"),
                    });
                }
            }
        }
        let end = (self.cursor + max_len).min(self.buffer.len());
        let slice = self.buffer[self.cursor..end].to_vec();
        self.cursor = end;
        if self.cursor >= self.buffer.len() {
            self.buffer.clear();
            self.buffer.shrink_to_fit();
            self.cursor = 0;
        }
        Ok(slice)
    }
}
