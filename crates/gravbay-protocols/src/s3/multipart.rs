//! Streaming S3 writer using single `PutObject` (< 5 MiB) or multipart upload (>= 5 MiB).

use async_trait::async_trait;
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use aws_sdk_s3::Client;
use gravbay_core::{CoreError, CoreResult, MultipartResumeState, RemoteWriter, UploadPartRecord};

use super::error::format_sdk_error;

/// Minimum S3 multipart upload part size (5 MiB).
pub const PART_SIZE: usize = 5 * 1024 * 1024;

/// Buffered streaming writer that commits atomically on `finish` and aborts on `abort`.
pub struct S3Writer {
    client: Client,
    bucket: String,
    key: String,
    upload_id: Option<String>,
    parts: Vec<CompletedPart>,
    buffer: Vec<u8>,
}

impl S3Writer {
    /// Create a new streaming writer targeting `bucket`/`key`.
    pub fn new(client: Client, bucket: String, key: String) -> Self {
        Self {
            client,
            bucket,
            key,
            upload_id: None,
            parts: Vec::new(),
            buffer: Vec::new(),
        }
    }

    /// Resume a previously suspended multipart upload from persisted `state`.
    pub fn resume(
        client: Client,
        bucket: String,
        key: String,
        state: &MultipartResumeState,
    ) -> Self {
        let parts = state
            .parts
            .iter()
            .map(|p| {
                CompletedPart::builder()
                    .part_number(p.part_number)
                    .e_tag(&p.etag)
                    .build()
            })
            .collect();
        Self {
            client,
            bucket,
            key,
            upload_id: Some(state.upload_id.clone()),
            parts,
            buffer: Vec::new(),
        }
    }

    fn snapshot_resume(&self) -> Option<MultipartResumeState> {
        let upload_id = self.upload_id.as_ref()?;
        if self.parts.is_empty() {
            return None;
        }
        let parts = self
            .parts
            .iter()
            .filter_map(|p| {
                Some(UploadPartRecord {
                    part_number: p.part_number()?,
                    etag: p.e_tag()?.to_string(),
                })
            })
            .collect();
        Some(MultipartResumeState {
            upload_id: upload_id.clone(),
            parts,
            part_size: PART_SIZE as u64,
        })
    }

    async fn flush_part(&mut self) -> CoreResult<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let upload_id = match self.upload_id.clone() {
            Some(id) => id,
            None => {
                let created = self
                    .client
                    .create_multipart_upload()
                    .bucket(&self.bucket)
                    .key(&self.key)
                    .send()
                    .await
                    .map_err(|e| map_s3_msg("create_multipart_upload", e))?;
                let id = created.upload_id().unwrap_or_default().to_string();
                self.upload_id = Some(id.clone());
                id
            }
        };

        let part_number = (self.parts.len() + 1) as i32;
        let payload = std::mem::take(&mut self.buffer);
        let resp = self
            .client
            .upload_part()
            .bucket(&self.bucket)
            .key(&self.key)
            .upload_id(&upload_id)
            .part_number(part_number)
            .body(ByteStream::from(payload))
            .send()
            .await
            .map_err(|e| map_s3_msg("upload_part", e))?;

        self.parts.push(
            CompletedPart::builder()
                .set_e_tag(resp.e_tag().map(str::to_string))
                .part_number(part_number)
                .build(),
        );
        Ok(())
    }

    async fn abort_inner(&mut self) {
        if let Some(upload_id) = self.upload_id.take() {
            let _ = self
                .client
                .abort_multipart_upload()
                .bucket(&self.bucket)
                .key(&self.key)
                .upload_id(upload_id)
                .send()
                .await;
        }
        self.buffer.clear();
        self.buffer.shrink_to_fit();
    }
}

#[async_trait]
impl RemoteWriter for S3Writer {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        let mut remaining = data;
        while !remaining.is_empty() {
            let need = PART_SIZE.saturating_sub(self.buffer.len());
            let take = need.min(remaining.len());
            self.buffer.extend_from_slice(&remaining[..take]);
            remaining = &remaining[take..];
            if self.buffer.len() == PART_SIZE {
                if let Err(err) = self.flush_part().await {
                    // Keep already-uploaded parts intact when a multipart upload has started
                    // so the transfer worker can resume or explicitly abort on cancel.
                    self.buffer.clear();
                    self.buffer.shrink_to_fit();
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        let Some(upload_id) = self.upload_id.clone() else {
            let payload = std::mem::take(&mut self.buffer);
            self.client
                .put_object()
                .bucket(&self.bucket)
                .key(&self.key)
                .body(ByteStream::from(payload))
                .send()
                .await
                .map_err(|e| map_s3_msg("put_object", e))?;
            return Ok(());
        };

        if !self.buffer.is_empty() {
            if let Err(err) = self.flush_part().await {
                self.abort_inner().await;
                return Err(err);
            }
        }

        let completed = CompletedMultipartUpload::builder()
            .set_parts(Some(std::mem::take(&mut self.parts)))
            .build();
        let res = self
            .client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(&self.key)
            .upload_id(upload_id)
            .multipart_upload(completed)
            .send()
            .await
            .map_err(|e| map_s3_msg("complete_multipart_upload", e));
        if res.is_err() {
            self.abort_inner().await;
        } else {
            self.upload_id = None;
        }
        res.map(|_| ())
    }

    async fn abort(mut self: Box<Self>) -> CoreResult<()> {
        self.abort_inner().await;
        Ok(())
    }

    async fn suspend(mut self: Box<Self>) -> Option<MultipartResumeState> {
        self.buffer.clear();
        self.buffer.shrink_to_fit();
        let snap = self.snapshot_resume();
        if snap.is_none() {
            self.abort_inner().await;
        }
        snap
    }

    fn resume_state(&self) -> Option<MultipartResumeState> {
        self.snapshot_resume()
    }
}

fn map_s3_msg<E, R>(op: &str, err: SdkError<E, R>) -> CoreError
where
    E: std::error::Error + ProvideErrorMetadata + 'static,
    R: std::fmt::Debug,
{
    CoreError::Connection {
        message: format!("S3 {op} failed: {}", format_sdk_error(&err)),
    }
}
