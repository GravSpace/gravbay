//! Amazon S3 and S3-compatible `RemoteFs` implementation using `aws-sdk-s3`.

use async_trait::async_trait;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client;
use chrono::{DateTime, Utc};
use gravbay_core::{
    Bookmark, CoreError, CoreResult, EntryKind, FsCapabilities, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};

use super::acl::{apply_object_acl, fetch_object_acl};
use super::connect::build_s3_client;
use super::error::{is_invalid_range, map_s3_err};
use super::keys::{copy_source, key_to_path, path_to_key, path_to_prefix};
use super::multipart::S3Writer;
use super::ops::{
    copy_s3_prefix_parallel, presign_s3_get, remove_s3_recursive, search_s3_dirs,
};
use super::reader::S3Reader;
use super::root::{
    attach_bucket_prefix, list_all_buckets, list_all_keys, require_bucket_and_path,
    resolve_bucket_and_path,
};

/// Async S3 / S3-compatible client (AWS, MinIO, Cloudflare R2, Wasabi, B2).
///
/// When `bucket` is `None`, `/` lists all accessible buckets and `/<bucket>/...` routes inside.
pub struct S3Client {
    client: Client,
    bucket: Option<String>,
}

impl S3Client {
    /// Build an S3 client from bookmark settings and verify bucket (or root) access.
    pub async fn connect(bookmark: &Bookmark, secret: Option<&SecretString>) -> CoreResult<Self> {
        let (client, bucket) = build_s3_client(bookmark, secret);
        let s3 = Self { client, bucket };
        // Verify credentials: list buckets in root mode, or root prefix when pinned.
        let _ = s3.list(&RemotePath::root()).await?;
        Ok(s3)
    }
}

#[async_trait]
impl RemoteFs for S3Client {
    fn protocol_name(&self) -> &'static str {
        "S3"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: true,
            supports_resume_download: true,
            supports_resume_upload: true,
            supports_rename: true,
            supports_write: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let Some((bucket, inner)) = resolve_bucket_and_path(self.bucket.as_deref(), path)? else {
            return list_all_buckets(&self.client).await;
        };
        let prefix = path_to_prefix(&inner);
        let mut entries = Vec::new();
        let mut token: Option<String> = None;

        loop {
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&bucket)
                .prefix(&prefix)
                .delimiter("/");
            if let Some(tok) = token.take() {
                req = req.continuation_token(tok);
            }
            let out = req.send().await.map_err(|e| map_s3_err(path.as_str(), e))?;

            for cp in out.common_prefixes() {
                if let Some(p) = cp.prefix() {
                    if let Some(rp) = key_to_path(p) {
                        let full = attach_bucket_prefix(&bucket, self.bucket.as_deref(), rp);
                        if full == *path
                            || entries
                                .iter()
                                .any(|e: &RemoteEntry| e.is_dir() && e.path == full)
                        {
                            continue;
                        }
                        entries.push(RemoteEntry {
                            name: full.file_name().to_string(),
                            path: full,
                            kind: EntryKind::Directory,
                            size: None,
                            modified: None,
                            permissions: None,
                            owner: None,
                        });
                    }
                }
            }
            for obj in out.contents() {
                let Some(key) = obj.key() else { continue };
                if key == prefix || key.ends_with('/') {
                    continue;
                }
                if let Some(rp) = key_to_path(key) {
                    let full = attach_bucket_prefix(&bucket, self.bucket.as_deref(), rp);
                    let modified = obj.last_modified().and_then(|dt| {
                        DateTime::<Utc>::from_timestamp(dt.secs(), dt.subsec_nanos())
                    });
                    entries.push(RemoteEntry {
                        name: full.file_name().to_string(),
                        path: full,
                        kind: EntryKind::File,
                        size: obj.size().and_then(|s| u64::try_from(s).ok()),
                        modified,
                        permissions: None,
                        owner: None,
                    });
                }
            }

            if out.is_truncated() == Some(true) {
                match out.next_continuation_token() {
                    Some(next) if !next.is_empty() => token = Some(next.to_string()),
                    _ => break,
                }
            } else {
                break;
            }
        }
        Ok(entries)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        if path.is_root() {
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
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "stat")?;
        if inner.is_root() {
            return Ok(RemoteEntry {
                name: bucket,
                path: path.clone(),
                kind: EntryKind::Directory,
                size: None,
                modified: None,
                permissions: None,
                owner: None,
            });
        }
        let key = path_to_key(&inner);
        match self
            .client
            .head_object()
            .bucket(&bucket)
            .key(&key)
            .send()
            .await
        {
            Ok(head) => {
                let modified = head
                    .last_modified()
                    .and_then(|dt| DateTime::<Utc>::from_timestamp(dt.secs(), dt.subsec_nanos()));
                Ok(RemoteEntry {
                    name: path.file_name().to_string(),
                    path: path.clone(),
                    kind: EntryKind::File,
                    size: head.content_length().and_then(|s| u64::try_from(s).ok()),
                    modified,
                    permissions: None,
                    owner: None,
                })
            }
            Err(_) => {
                let prefix = path_to_prefix(&inner);
                let out = self
                    .client
                    .list_objects_v2()
                    .bucket(&bucket)
                    .prefix(&prefix)
                    .max_keys(1)
                    .send()
                    .await
                    .map_err(|e| map_s3_err(path.as_str(), e))?;
                if out.key_count().unwrap_or(0) > 0
                    || !out.contents().is_empty()
                    || !out.common_prefixes().is_empty()
                {
                    Ok(RemoteEntry {
                        name: path.file_name().to_string(),
                        path: path.clone(),
                        kind: EntryKind::Directory,
                        size: None,
                        modified: None,
                        permissions: None,
                        owner: None,
                    })
                } else {
                    Err(CoreError::NotFound {
                        path: path.as_str().to_string(),
                    })
                }
            }
        }
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "mkdir")?;
        if inner.is_root() {
            self.client
                .create_bucket()
                .bucket(&bucket)
                .send()
                .await
                .map_err(|e| map_s3_err(path.as_str(), e))?;
            return Ok(());
        }
        let marker = path_to_prefix(&inner);
        self.client
            .put_object()
            .bucket(&bucket)
            .key(marker)
            .body(ByteStream::from_static(b""))
            .send()
            .await
            .map_err(|e| map_s3_err(path.as_str(), e))?;
        Ok(())
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let (from_b, from_inner) =
            require_bucket_and_path(self.bucket.as_deref(), from, "rename")?;
        let (to_b, to_inner) = require_bucket_and_path(self.bucket.as_deref(), to, "rename")?;
        if from_b != to_b {
            return Err(CoreError::Unsupported {
                operation: "cross-bucket rename",
                protocol: "S3",
            });
        }
        let from_key = path_to_key(&from_inner);
        let to_key = path_to_key(&to_inner);
        let entry = self.stat(from).await?;
        if entry.is_dir() {
            let from_prefix = path_to_prefix(&from_inner);
            let to_prefix = path_to_prefix(&to_inner);
            let keys = list_all_keys(&self.client, &from_b, &from_prefix).await?;
            copy_s3_prefix_parallel(&self.client, &from_b, &from_prefix, &to_prefix, keys).await?;
            self.remove(from, true).await
        } else {
            self.client
                .copy_object()
                .bucket(&from_b)
                .copy_source(copy_source(&from_b, &from_key))
                .key(&to_key)
                .send()
                .await
                .map_err(|e| map_s3_err(from.as_str(), e))?;
            self.client
                .delete_object()
                .bucket(&from_b)
                .key(&from_key)
                .send()
                .await
                .map_err(|e| map_s3_err(from.as_str(), e))?;
            Ok(())
        }
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "remove")?;
        if inner.is_root() {
            if recursive {
                let keys = list_all_keys(&self.client, &bucket, "").await?;
                if !keys.is_empty() {
                    remove_s3_recursive(&self.client, &bucket, &inner, keys).await?;
                }
            }
            self.client
                .delete_bucket()
                .bucket(&bucket)
                .send()
                .await
                .map_err(|e| map_s3_err(path.as_str(), e))?;
            return Ok(());
        }
        let entry = self.stat(path).await?;
        if entry.is_dir() && recursive {
            let keys = list_all_keys(&self.client, &bucket, &path_to_prefix(&inner)).await?;
            remove_s3_recursive(&self.client, &bucket, &inner, keys).await
        } else {
            let key = if entry.is_dir() {
                path_to_prefix(&inner)
            } else {
                path_to_key(&inner)
            };
            self.client
                .delete_object()
                .bucket(&bucket)
                .key(key)
                .send()
                .await
                .map_err(|e| map_s3_err(path.as_str(), e))?;
            Ok(())
        }
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "S3",
        })
    }

    async fn get_object_acl(&self, path: &RemotePath) -> CoreResult<Option<String>> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "get ACL")?;
        fetch_object_acl(&self.client, &bucket, &inner).await
    }

    async fn set_object_acl(&self, path: &RemotePath, acl: &str) -> CoreResult<()> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "set ACL")?;
        apply_object_acl(&self.client, &bucket, &inner, acl).await
    }

    async fn presign_get(&self, path: &RemotePath, ttl_secs: u64) -> CoreResult<String> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "presign")?;
        presign_s3_get(&self.client, &bucket, &inner, ttl_secs).await
    }

    async fn search_dirs(
        &self,
        base: &RemotePath,
        query: &str,
        limit: usize,
    ) -> CoreResult<Vec<RemotePath>> {
        let Some((bucket, inner)) = resolve_bucket_and_path(self.bucket.as_deref(), base)? else {
            let q = query.trim().to_ascii_lowercase();
            return Ok(list_all_buckets(&self.client)
                .await?
                .into_iter()
                .filter(|b| q.is_empty() || b.name.to_ascii_lowercase().contains(&q))
                .take(limit)
                .map(|b| b.path)
                .collect());
        };
        let found = search_s3_dirs(&self.client, &bucket, &inner, query, limit).await?;
        Ok(found
            .into_iter()
            .map(|p| attach_bucket_prefix(&bucket, self.bucket.as_deref(), p))
            .collect())
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "read")?;
        let end = offset.saturating_add(len.saturating_sub(1) as u64);
        let resp = match self
            .client
            .get_object()
            .bucket(&bucket)
            .key(path_to_key(&inner))
            .range(format!("bytes={offset}-{end}"))
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(err) if is_invalid_range(&err) => return Ok(Vec::new()),
            Err(err) => return Err(map_s3_err(path.as_str(), err)),
        };
        let data = resp
            .body
            .collect()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("S3 body read failed: {e}"),
            })?;
        Ok(data.into_bytes().to_vec())
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        if offset > 0 {
            return Err(CoreError::Unsupported {
                operation: "offset write",
                protocol: "S3",
            });
        }
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "write")?;
        self.client
            .put_object()
            .bucket(&bucket)
            .key(path_to_key(&inner))
            .body(ByteStream::from(data.to_vec()))
            .send()
            .await
            .map_err(|e| map_s3_err(path.as_str(), e))?;
        Ok(())
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "read")?;
        let reader = S3Reader::open(&self.client, &bucket, &inner, offset).await?;
        Ok(Some(Box::new(reader)))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if offset > 0 {
            return Err(CoreError::Unsupported {
                operation: "upload resume without multipart state",
                protocol: "S3",
            });
        }
        let (bucket, inner) = require_bucket_and_path(self.bucket.as_deref(), path, "write")?;
        Ok(Some(Box::new(S3Writer::new(
            self.client.clone(),
            bucket,
            path_to_key(&inner),
        ))))
    }

    async fn open_write_resumable(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
        resume: Option<&gravbay_core::MultipartResumeState>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if let Some(state) = resume {
            if state.completed_bytes() == offset {
                let (bucket, inner) =
                    require_bucket_and_path(self.bucket.as_deref(), path, "write")?;
                return Ok(Some(Box::new(S3Writer::resume(
                    self.client.clone(),
                    bucket,
                    path_to_key(&inner),
                    state,
                ))));
            }
        }
        self.open_write(path, offset, truncate).await
    }

    async fn abort_multipart_upload(&self, path: &RemotePath, upload_id: &str) -> CoreResult<()> {
        let Ok((bucket, inner)) = require_bucket_and_path(self.bucket.as_deref(), path, "abort")
        else {
            return Ok(());
        };
        let _ = self
            .client
            .abort_multipart_upload()
            .bucket(&bucket)
            .key(path_to_key(&inner))
            .upload_id(upload_id)
            .send()
            .await;
        Ok(())
    }

    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}
