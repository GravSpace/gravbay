//! Protocol-agnostic remote filesystem trait.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult, Permissions, RemoteEntry, RemotePath};

/// Recorded ETag and part number for a completed S3 multipart upload part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadPartRecord {
    /// 1-based S3 part number.
    pub part_number: i32,
    /// ETag returned by `UploadPart`.
    pub etag: String,
}

/// Persisted state allowing an interrupted S3 multipart upload to resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartResumeState {
    /// S3 multipart upload identifier.
    pub upload_id: String,
    /// Completed parts in ascending order (each `part_size` bytes except possibly the last).
    pub parts: Vec<UploadPartRecord>,
    /// Fixed part size in bytes used for completed parts.
    pub part_size: u64,
}

impl MultipartResumeState {
    /// Safe byte offset covered by all completed multipart parts.
    #[must_use]
    pub fn completed_bytes(&self) -> u64 {
        (self.parts.len() as u64).saturating_mul(self.part_size)
    }
}

/// Feature capabilities exposed by a connected remote backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FsCapabilities {
    /// Supports POSIX `chmod` (`SFTP` `SETSTAT` or `FTP` `SITE CHMOD`).
    pub supports_chmod: bool,
    /// Supports S3 canned object ACLs (`private`, `public-read`, etc.).
    pub supports_object_acl: bool,
    /// Supports ranged reads for download resume.
    pub supports_resume_download: bool,
    /// Supports offset/multipart writes for upload resume.
    pub supports_resume_upload: bool,
    /// Supports atomic rename/move.
    pub supports_rename: bool,
}

/// Streaming reader handle for sequential downloads without reopening per chunk.
#[async_trait]
pub trait RemoteReader: Send {
    /// Read up to `max_len` bytes from the current position. Empty means EOF.
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>>;
}

/// Streaming writer handle for sequential uploads without reopening per chunk.
#[async_trait]
pub trait RemoteWriter: Send {
    /// Append `data` sequentially at the current handle position.
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()>;

    /// Flush buffered bytes and close the remote handle cleanly.
    async fn finish(self: Box<Self>) -> CoreResult<()>;

    /// Abort an in-progress write when paused or cancelled (no-op by default).
    ///
    /// Backends that commit atomically on `finish` (such as S3 multipart or
    /// WebDAV streaming PUT) override this to avoid publishing partial files.
    async fn abort(self: Box<Self>) -> CoreResult<()> {
        Ok(())
    }

    /// Suspend an in-progress write on pause without discarding resumable parts.
    ///
    /// Backends that support multipart resume return `Some(state)` without aborting;
    /// others fall back to [`Self::abort`] and return `None`.
    async fn suspend(self: Box<Self>) -> Option<MultipartResumeState> {
        let _ = self.abort().await;
        None
    }

    /// Snapshot resumable multipart state, if any parts have already been committed.
    fn resume_state(&self) -> Option<MultipartResumeState> {
        None
    }
}

/// Async abstraction implemented by SFTP, FTP/FTPS, WebDAV, and S3 backends.
#[async_trait]
pub trait RemoteFs: Send + Sync {
    /// Human-readable protocol name (e.g., `"SFTP"`).
    fn protocol_name(&self) -> &'static str;

    /// Backend capability flags.
    fn capabilities(&self) -> FsCapabilities;

    /// Return the initial home or working directory for this session.
    async fn home_dir(&self) -> CoreResult<RemotePath>;

    /// List direct children of `path`.
    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>>;

    /// Fetch metadata for a single remote path.
    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry>;

    /// Create a directory at `path`.
    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()>;

    /// Rename or move an entry from `from` to `to`.
    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()>;

    /// Remove a file or directory (empty directory or recursive if `recursive`).
    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()>;

    /// Update POSIX permissions on `path`.
    async fn chmod(&self, path: &RemotePath, permissions: Permissions) -> CoreResult<()>;

    /// Fetch the current canned object ACL (for S3/MinIO backends), if supported.
    async fn get_object_acl(&self, _path: &RemotePath) -> CoreResult<Option<String>> {
        Ok(None)
    }

    /// Update the canned object ACL (e.g. `"private"`, `"public-read"`) on S3/MinIO backends.
    async fn set_object_acl(&self, _path: &RemotePath, _acl: &str) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "object ACL",
            protocol: self.protocol_name(),
        })
    }

    /// Generate a temporary pre-signed GET URL for `path` (S3/MinIO), valid for `ttl_secs`.
    async fn presign_get(&self, _path: &RemotePath, _ttl_secs: u64) -> CoreResult<String> {
        Err(CoreError::Unsupported {
            operation: "presigned URL",
            protocol: self.protocol_name(),
        })
    }

    /// Search for subdirectories matching `query` (case-insensitive) under `base`.
    ///
    /// Default implementation performs a bounded breadth-first walk using [`Self::list`].
    /// Object-store backends such as S3 override this with a single-pass prefix scan.
    async fn search_dirs(
        &self,
        base: &RemotePath,
        query: &str,
        limit: usize,
    ) -> CoreResult<Vec<RemotePath>> {
        const MAX_DEPTH: usize = 3;
        const MAX_VISITED: usize = 120;
        let max_out = limit.max(1);
        let needle = query.trim().to_ascii_lowercase();
        let mut queue = std::collections::VecDeque::from([(base.clone(), 0_usize)]);
        let mut visited = 0_usize;
        let mut out = Vec::new();

        while let Some((dir, depth)) = queue.pop_front() {
            if visited >= MAX_VISITED || out.len() >= max_out {
                break;
            }
            visited += 1;
            let entries = match self.list(&dir).await {
                Ok(list) => list,
                Err(_) if depth > 0 => continue,
                Err(err) => return Err(err),
            };
            for entry in entries {
                if !entry.is_dir() {
                    continue;
                }
                let matched = needle.is_empty()
                    || entry.name.to_ascii_lowercase().contains(&needle)
                    || entry.path.as_str().to_ascii_lowercase().contains(&needle);
                if matched {
                    out.push(entry.path.clone());
                    if out.len() >= max_out {
                        break;
                    }
                }
                if depth + 1 < MAX_DEPTH {
                    queue.push_back((entry.path, depth + 1));
                }
            }
        }
        Ok(out)
    }

    /// Read a byte chunk starting at `offset` (used for streaming and resume).
    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>>;

    /// Write a byte chunk at `offset` (creates or appends for resume).
    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()>;

    /// Open a persistent reader handle starting at `offset`.
    ///
    /// Backends returning `Ok(None)` fall back to [`RemoteFs::read_chunk`].
    async fn open_read(
        &self,
        _path: &RemotePath,
        _offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        Ok(None)
    }

    /// Open a persistent writer handle starting at `offset`.
    ///
    /// When `truncate` is `true`, existing remote content is discarded first.
    /// Backends returning `Ok(None)` fall back to [`RemoteFs::write_chunk`].
    async fn open_write(
        &self,
        _path: &RemotePath,
        _offset: u64,
        _truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        Ok(None)
    }

    /// Return `false` once the underlying connection is known to be closed or dropped.
    ///
    /// Backends that do not track liveness default to `true`.
    fn is_connected(&self) -> bool {
        true
    }

    /// Open a persistent writer handle, optionally resuming an S3 multipart upload.
    async fn open_write_resumable(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
        _resume: Option<&MultipartResumeState>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        self.open_write(path, offset, truncate).await
    }

    /// Open a persistent writer handle with an optional known total payload size.
    ///
    /// Backends such as WebDAV use `total_size` to set `Content-Length` instead of
    /// chunked transfer encoding; Telegram uses it to plan multi-part splitting.
    async fn open_write_sized(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
        resume: Option<&MultipartResumeState>,
        _total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        self.open_write_resumable(path, offset, truncate, resume)
            .await
    }

    /// Abort a previously suspended multipart upload to avoid orphaned storage parts.
    async fn abort_multipart_upload(&self, _path: &RemotePath, _upload_id: &str) -> CoreResult<()> {
        Ok(())
    }

    /// Close the remote session gracefully.
    async fn close(&self) -> CoreResult<()>;
}
