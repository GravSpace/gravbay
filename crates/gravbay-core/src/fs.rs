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

/// Backend storage quota metrics returned by providers that expose capacity (e.g. Google Drive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageQuota {
    /// Bytes currently used on the remote backend (if reported).
    pub used_bytes: Option<u64>,
    /// Total capacity limit in bytes (`None` if unlimited or unknown).
    pub limit_bytes: Option<u64>,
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
    /// Supports creating, uploading, or deleting entries in this session.
    pub supports_write: bool,
}

/// High-level access/role summary exposed to the UI (e.g. Telegram Drive).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccessSummary {
    /// Short pill label (e.g. `"Admin"`, `"Contributor"`, `"Read-only"`).
    pub role_label: String,
    /// Human-readable target type (e.g. `"Broadcast Channel"`, `"Supergroup"`).
    pub target_kind: String,
    /// Copyable target identifier (e.g. Telegram channel/group ID).
    pub target_id: Option<String>,
    /// True when the current account can invite/manage members or invite links.
    pub can_manage_members: bool,
    /// True for single-user targets like Telegram Saved Messages.
    pub is_saved_messages: bool,
    /// Optional reminder about the pinned index manifest.
    pub manifest_note: Option<String>,
    /// Number of uncompacted oplog mutations since the last pinned snapshot.
    pub oplog_pending: Option<usize>,
}

/// Effective member permission tier shown in the access manager dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberRole {
    /// Channel/group creator.
    Owner,
    /// Full administrator (manages manifest and members).
    Admin,
    /// Permitted to upload new files (cannot rename/mkdir/edit manifest).
    Contributor,
    /// Download and preview only.
    ReadOnly,
}

impl MemberRole {
    /// Short label displayed next to a member row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Owner => "Owner",
            Self::Admin => "Admin",
            Self::Contributor => "Contributor",
            Self::ReadOnly => "Read-only",
        }
    }
}

/// One member row returned by a backend supporting member management.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteMember {
    /// Backend user identifier.
    pub user_id: i64,
    /// Optional MTProto access hash needed to edit member rights.
    pub access_hash: Option<i64>,
    /// Display name (first/last name or fallback ID).
    pub display_name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Current effective role.
    pub role: MemberRole,
    /// True when this row represents the logged-in account.
    pub is_self: bool,
}

/// Active private invite link for joining a shared storage target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInviteLink {
    /// Invite URL (e.g. `https://t.me/+...`).
    pub link: String,
    /// Optional human-readable label.
    pub title: Option<String>,
    /// Number of joins using this link.
    pub usage: i32,
    /// Optional maximum join count.
    pub usage_limit: Option<i32>,
    /// True if revoked.
    pub revoked: bool,
}

/// Loaded snapshot displayed inside the Manage Access dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccessSnapshot {
    /// Current session access summary.
    pub summary: RemoteAccessSummary,
    /// Visible members/participants.
    pub members: Vec<RemoteMember>,
    /// Active exported invite links (empty when not permitted).
    pub invites: Vec<RemoteInviteLink>,
    /// True when default group permissions currently forbid sending files/media.
    pub default_read_only: bool,
    /// True when default group upload permission can be toggled by this account.
    pub can_toggle_default_upload: bool,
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

    /// Search files across indexed folders (e.g., Telegram Drive & Storage Pool SQLite, `N5`).
    ///
    /// Backends without a local/remote search index return [`CoreError::Unsupported`].
    async fn search(&self, _query: &str, _limit: usize) -> CoreResult<Vec<RemoteEntry>> {
        Err(CoreError::Unsupported {
            operation: "cross-folder search",
            protocol: self.protocol_name(),
        })
    }

    /// Return optional storage quota metrics (`used_bytes`, `limit_bytes`) when supported.
    async fn storage_quota(&self) -> CoreResult<Option<StorageQuota>> {
        Ok(None)
    }

    /// Return optional access/role summary for UI pills and Manage Access entry points.
    fn access_summary(&self) -> Option<RemoteAccessSummary> {
        None
    }

    /// Load members, active invite links, and default upload policy (Telegram Drive).
    async fn load_access_snapshot(&self) -> CoreResult<RemoteAccessSnapshot> {
        Err(CoreError::Unsupported {
            operation: "member access",
            protocol: self.protocol_name(),
        })
    }

    /// Create a new private invite link for this shared storage target.
    async fn create_invite_link(&self, _title: Option<String>) -> CoreResult<RemoteInviteLink> {
        Err(CoreError::Unsupported {
            operation: "create invite link",
            protocol: self.protocol_name(),
        })
    }

    /// Revoke an existing private invite link.
    async fn revoke_invite_link(&self, _link: &str) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "revoke invite link",
            protocol: self.protocol_name(),
        })
    }

    /// Invite a user to this storage target by `@username`.
    async fn invite_member(&self, _username: &str) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "invite member",
            protocol: self.protocol_name(),
        })
    }

    /// Update a member's effective role (`Contributor` or `ReadOnly`).
    async fn set_member_role(
        &self,
        _user_id: i64,
        _access_hash: Option<i64>,
        _role: MemberRole,
    ) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "set member role",
            protocol: self.protocol_name(),
        })
    }

    /// Toggle whether regular members may upload files by default (megagroup only).
    async fn set_default_upload(&self, _allow_upload: bool) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "default upload policy",
            protocol: self.protocol_name(),
        })
    }

    /// Force compaction of pending oplog mutations into a fresh pinned snapshot.
    async fn compact_index(&self) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "compact index",
            protocol: self.protocol_name(),
        })
    }

    /// Rebuild the remote folder index by scanning message captions and history.
    async fn rebuild_index_from_captions(&self) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "rebuild index",
            protocol: self.protocol_name(),
        })
    }

    /// Close the remote session gracefully.
    async fn close(&self) -> CoreResult<()>;
}
