//! Amazon S3 and S3-compatible `RemoteFs` implementation using `aws-sdk-s3`.

use async_trait::async_trait;
use aws_credential_types::Credentials;
use aws_sdk_s3::config::{BehaviorVersion, Region};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client;
use chrono::{DateTime, Utc};
use gravbay_core::{
    AuthMethod, Bookmark, CoreError, CoreResult, EntryKind, FsCapabilities, Permissions,
    RemoteEntry, RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};

use super::acl::{apply_object_acl, fetch_object_acl};
use super::error::{is_invalid_range, map_s3_err};
use super::keys::{copy_source, key_to_path, path_to_key, path_to_prefix};
use super::multipart::S3Writer;
use super::ops::{presign_s3_get, remove_s3_recursive, search_s3_dirs};
use super::reader::S3Reader;

/// Async S3 / S3-compatible client (AWS, MinIO, Cloudflare R2, Wasabi, B2).
pub struct S3Client {
    client: Client,
    bucket: String,
}

impl S3Client {
    /// Build an S3 client from bookmark settings and verify bucket access.
    pub async fn connect(bookmark: &Bookmark, secret: Option<&SecretString>) -> CoreResult<Self> {
        let bucket = bookmark
            .bucket
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .ok_or_else(|| CoreError::Config {
                message: "S3 bookmark requires a bucket name".to_string(),
            })?
            .to_string();

        let access_key = match &bookmark.auth {
            AuthMethod::S3AccessKey { access_key_id } => access_key_id.trim(),
            _ => bookmark.username.trim(),
        };
        let secret_key = secret.map(|s| s.expose_secret()).unwrap_or("");
        let creds = Credentials::new(access_key, secret_key, None, None, "gravbay-keyring");

        let region = bookmark
            .region
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .unwrap_or("us-east-1")
            .to_string();

        let mut cfg = aws_sdk_s3::config::Builder::new()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new(region))
            .credentials_provider(creds)
            .force_path_style(bookmark.force_path_style);

        let endpoint = bookmark
            .endpoint
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .or_else(|| {
                let host = bookmark.host.trim();
                (!host.is_empty()).then(|| {
                    if host.starts_with("http://") || host.starts_with("https://") {
                        host.to_string()
                    } else {
                        let scheme = if bookmark.tls_enabled() {
                            "https"
                        } else {
                            "http"
                        };
                        format!("{scheme}://{host}:{}", bookmark.port)
                    }
                })
            });
        if let Some(ep) = endpoint {
            cfg = cfg.endpoint_url(ep);
        }

        let client = Client::from_conf(cfg.build());
        let s3 = Self { client, bucket };
        // Verify credentials and bucket reachability without requiring ListBuckets.
        let _ = s3.list(&RemotePath::root()).await?;
        Ok(s3)
    }

    async fn list_all_keys(&self, prefix: &str) -> CoreResult<Vec<String>> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(prefix);
            if let Some(tok) = token.take() {
                req = req.continuation_token(tok);
            }
            let out = req.send().await.map_err(|e| map_s3_err(&self.bucket, e))?;
            for obj in out.contents() {
                if let Some(k) = obj.key() {
                    keys.push(k.to_string());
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
        Ok(keys)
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
        let prefix = path_to_prefix(path);
        let mut entries = Vec::new();
        let mut token: Option<String> = None;

        loop {
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(&prefix)
                .delimiter("/");
            if let Some(tok) = token.take() {
                req = req.continuation_token(tok);
            }
            let out = req.send().await.map_err(|e| map_s3_err(path.as_str(), e))?;

            for cp in out.common_prefixes() {
                if let Some(p) = cp.prefix() {
                    if let Some(rp) = key_to_path(p) {
                        if rp == *path
                            || entries
                                .iter()
                                .any(|e: &RemoteEntry| e.is_dir() && e.path == rp)
                        {
                            continue;
                        }
                        entries.push(RemoteEntry {
                            name: rp.file_name().to_string(),
                            path: rp,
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
                    let modified = obj.last_modified().and_then(|dt| {
                        DateTime::<Utc>::from_timestamp(dt.secs(), dt.subsec_nanos())
                    });
                    entries.push(RemoteEntry {
                        name: rp.file_name().to_string(),
                        path: rp,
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
        if path.as_str() == "/" {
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
        let key = path_to_key(path);
        match self
            .client
            .head_object()
            .bucket(&self.bucket)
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
                let prefix = path_to_prefix(path);
                let out = self
                    .client
                    .list_objects_v2()
                    .bucket(&self.bucket)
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
        let marker = path_to_prefix(path);
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(marker)
            .body(ByteStream::from_static(b""))
            .send()
            .await
            .map_err(|e| map_s3_err(path.as_str(), e))?;
        Ok(())
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let from_key = path_to_key(from);
        let to_key = path_to_key(to);
        let entry = self.stat(from).await?;
        if entry.is_dir() {
            let from_prefix = path_to_prefix(from);
            let to_prefix = path_to_prefix(to);
            for key in self.list_all_keys(&from_prefix).await? {
                let suffix = key.strip_prefix(&from_prefix).unwrap_or(&key);
                let dest_key = format!("{to_prefix}{suffix}");
                self.client
                    .copy_object()
                    .bucket(&self.bucket)
                    .copy_source(copy_source(&self.bucket, &key))
                    .key(&dest_key)
                    .send()
                    .await
                    .map_err(|e| map_s3_err(&key, e))?;
            }
            self.remove(from, true).await
        } else {
            self.client
                .copy_object()
                .bucket(&self.bucket)
                .copy_source(copy_source(&self.bucket, &from_key))
                .key(&to_key)
                .send()
                .await
                .map_err(|e| map_s3_err(from.as_str(), e))?;
            self.client
                .delete_object()
                .bucket(&self.bucket)
                .key(&from_key)
                .send()
                .await
                .map_err(|e| map_s3_err(from.as_str(), e))?;
            Ok(())
        }
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let entry = self.stat(path).await?;
        if entry.is_dir() && recursive {
            let keys = self.list_all_keys(&path_to_prefix(path)).await?;
            remove_s3_recursive(&self.client, &self.bucket, path, keys).await
        } else {
            let key = if entry.is_dir() {
                path_to_prefix(path)
            } else {
                path_to_key(path)
            };
            self.client
                .delete_object()
                .bucket(&self.bucket)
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
        fetch_object_acl(&self.client, &self.bucket, path).await
    }

    async fn set_object_acl(&self, path: &RemotePath, acl: &str) -> CoreResult<()> {
        apply_object_acl(&self.client, &self.bucket, path, acl).await
    }

    async fn presign_get(&self, path: &RemotePath, ttl_secs: u64) -> CoreResult<String> {
        presign_s3_get(&self.client, &self.bucket, path, ttl_secs).await
    }

    async fn search_dirs(
        &self,
        base: &RemotePath,
        query: &str,
        limit: usize,
    ) -> CoreResult<Vec<RemotePath>> {
        search_s3_dirs(&self.client, &self.bucket, base, query, limit).await
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = offset.saturating_add(len.saturating_sub(1) as u64);
        let resp = match self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(path_to_key(path))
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
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(path_to_key(path))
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
        let reader = S3Reader::open(&self.client, &self.bucket, path, offset).await?;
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
        Ok(Some(Box::new(S3Writer::new(
            self.client.clone(),
            self.bucket.clone(),
            path_to_key(path),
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
                return Ok(Some(Box::new(S3Writer::resume(
                    self.client.clone(),
                    self.bucket.clone(),
                    path_to_key(path),
                    state,
                ))));
            }
        }
        self.open_write(path, offset, truncate).await
    }

    async fn abort_multipart_upload(&self, path: &RemotePath, upload_id: &str) -> CoreResult<()> {
        let _ = self
            .client
            .abort_multipart_upload()
            .bucket(&self.bucket)
            .key(path_to_key(path))
            .upload_id(upload_id)
            .send()
            .await;
        Ok(())
    }

    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}
