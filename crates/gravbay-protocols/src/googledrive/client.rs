//! `RemoteFs` implementation for Google Drive API v3 with auto-refreshing OAuth tokens.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gravbay_core::{
    AuthMethod, Bookmark, CoreError, CoreResult, FsCapabilities, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString, StorageQuota,
};
use tokio::sync::{Mutex, RwLock};

use super::api::{
    create_folder, fetch_quota, find_child, init_resumable_upload, list_children, map_http_err,
    DRIVE_FILES_URL,
};
use super::auth::{refresh_access_token, resolve_oauth_client};
use super::root_path::resolve_root_folder;
use super::transfer::{DriveReader, DriveWriter};
use super::GoogleOAuthCredentials;

const MAX_DIR_CACHE_ENTRIES: usize = 2_048;

fn cache_dir_id(cache: &mut HashMap<String, String>, root_id: &str, path: String, id: String) {
    if !cache.contains_key(&path) && cache.len() >= MAX_DIR_CACHE_ENTRIES {
        cache.clear();
        cache.insert("/".to_string(), root_id.to_string());
    }
    cache.insert(path, id);
}

struct TokenState {
    access_token: String,
    expires_at: Instant,
}

/// Async Google Drive client scoped to a configured Drive root folder (default `"gravbay"`).
pub struct GoogleDriveClient {
    http: reqwest::Client,
    client_id: String,
    client_secret: Option<SecretString>,
    refresh_token: SecretString,
    token: Mutex<TokenState>,
    root_folder_id: String,
    dir_cache: RwLock<HashMap<String, String>>,
    connected: AtomicBool,
}

impl GoogleDriveClient {
    /// Connect to Google Drive using stored OAuth credentials and ensure the root folder exists.
    pub async fn connect(bookmark: &Bookmark, creds: &GoogleOAuthCredentials) -> CoreResult<Self> {
        let AuthMethod::GoogleDrive {
            client_id,
            root_folder,
            ..
        } = &bookmark.auth
        else {
            return Err(CoreError::Config {
                message: "bookmark is not configured for Google Drive OAuth".to_string(),
            });
        };
        let refresh = creds
            .refresh_token
            .clone()
            .filter(|s| !s.expose_secret().is_empty())
            .ok_or_else(|| CoreError::AuthFailed {
                target: "Google Drive".to_string(),
                reason: "not signed in; open the bookmark and click Sign in with Google"
                    .to_string(),
            })?;
        let http = crate::http::shared_client()?;
        let oauth = resolve_oauth_client(client_id, creds.client_secret.as_ref())?;
        let tok = refresh_access_token(
            &http,
            &oauth.client_id,
            oauth.client_secret.as_ref(),
            &refresh,
        )
        .await?;
        let root_id = resolve_root_folder(&http, &tok.access_token, root_folder).await?;
        let mut cache = HashMap::new();
        cache.insert("/".to_string(), root_id.clone());
        Ok(Self {
            http,
            client_id: oauth.client_id,
            client_secret: oauth.client_secret,
            refresh_token: refresh,
            token: Mutex::new(TokenState {
                access_token: tok.access_token,
                expires_at: Instant::now() + Duration::from_secs(tok.expires_in.saturating_sub(60)),
            }),
            root_folder_id: root_id,
            dir_cache: RwLock::new(cache),
            connected: AtomicBool::new(true),
        })
    }

    async fn bearer(&self) -> CoreResult<String> {
        let mut state = self.token.lock().await;
        if Instant::now() >= state.expires_at {
            match refresh_access_token(
                &self.http,
                &self.client_id,
                self.client_secret.as_ref(),
                &self.refresh_token,
            )
            .await
            {
                Ok(tok) => {
                    state.access_token = tok.access_token;
                    state.expires_at =
                        Instant::now() + Duration::from_secs(tok.expires_in.saturating_sub(60));
                }
                Err(err) => {
                    self.connected.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
        }
        Ok(state.access_token.clone())
    }

    async fn resolve_id(&self, path: &RemotePath) -> CoreResult<String> {
        let key = path.as_str();
        if key == "/" {
            return Ok(self.root_folder_id.clone());
        }
        if let Some(cached) = self.dir_cache.read().await.get(key).cloned() {
            return Ok(cached);
        }
        let token = self.bearer().await?;
        let mut cur_id = self.root_folder_id.clone();
        let mut built = String::new();
        for seg in key.trim_start_matches('/').split('/').filter(|s| !s.is_empty()) {
            built.push('/');
            built.push_str(seg);
            if let Some(cached) = self.dir_cache.read().await.get(&built).cloned() {
                cur_id = cached;
                continue;
            }
            let found = find_child(&self.http, &token, &cur_id, seg, false)
                .await?
                .ok_or_else(|| CoreError::NotFound {
                    path: built.clone(),
                })?;
            if found.is_folder() {
                let mut cache = self.dir_cache.write().await;
                cache_dir_id(&mut cache, &self.root_folder_id, built.clone(), found.id.clone());
            }
            cur_id = found.id;
        }
        Ok(cur_id)
    }

    async fn resolve_parent_and_name(&self, path: &RemotePath) -> CoreResult<(String, String)> {
        let parent = path.parent().unwrap_or_else(RemotePath::root);
        let name = path.file_name();
        if name.is_empty() || path.as_str() == "/" {
            return Err(CoreError::InvalidPath {
                path: path.as_str().to_string(),
                reason: "root directory cannot be mutated".to_string(),
            });
        }
        let parent_id = self.resolve_id(&parent).await?;
        Ok((parent_id, name.to_string()))
    }
}

#[async_trait]
impl RemoteFs for GoogleDriveClient {
    fn protocol_name(&self) -> &'static str {
        "Google Drive"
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
        let id = self.resolve_id(path).await?;
        let token = self.bearer().await?;
        let files = list_children(&self.http, &token, &id).await?;
        let mut out = Vec::with_capacity(files.len());
        let mut cache = self.dir_cache.write().await;
        for f in files {
            let is_dir = f.is_folder();
            let fid = f.id.clone();
            if let Ok(entry) = f.into_entry(path) {
                if is_dir {
                    cache_dir_id(&mut cache, &self.root_folder_id, entry.path.as_str().to_string(), fid);
                }
                out.push(entry);
            }
        }
        Ok(out)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        if path.as_str() == "/" {
            return Ok(RemoteEntry {
                name: "/".to_string(),
                path: RemotePath::root(),
                kind: gravbay_core::EntryKind::Directory,
                size: Some(0),
                modified: None,
                permissions: None,
                owner: None,
            });
        }
        let parent = path.parent().unwrap_or_else(RemotePath::root);
        let (parent_id, name) = self.resolve_parent_and_name(path).await?;
        let token = self.bearer().await?;
        let f = find_child(&self.http, &token, &parent_id, &name, false)
            .await?
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        f.into_entry(&parent)
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        let (parent_id, name) = self.resolve_parent_and_name(path).await?;
        let token = self.bearer().await?;
        if find_child(&self.http, &token, &parent_id, &name, true)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let created = create_folder(&self.http, &token, &parent_id, &name).await?;
        let mut cache = self.dir_cache.write().await;
        cache_dir_id(&mut cache, &self.root_folder_id, path.as_str().to_string(), created.id);
        Ok(())
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let file_id = self.resolve_id(from).await?;
        let (old_parent, _) = self.resolve_parent_and_name(from).await?;
        let (new_parent, new_name) = self.resolve_parent_and_name(to).await?;
        let token = self.bearer().await?;
        let mut req = self
            .http
            .patch(format!("{DRIVE_FILES_URL}/{file_id}"))
            .bearer_auth(&token)
            .header("Content-Type", "application/json")
            .body(serde_json::json!({ "name": new_name }).to_string());
        if old_parent != new_parent {
            req = req.query(&[
                ("addParents", new_parent.as_str()),
                ("removeParents", old_parent.as_str()),
            ]);
        }
        let resp = req.send().await.map_err(|e| CoreError::Connection {
            message: format!("Drive rename failed: {e}"),
        })?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_err("rename", status, &body));
        }
        let mut cache = self.dir_cache.write().await;
        cache.clear();
        cache.insert("/".to_string(), self.root_folder_id.clone());
        Ok(())
    }

    async fn remove(&self, path: &RemotePath, _recursive: bool) -> CoreResult<()> {
        let id = self.resolve_id(path).await?;
        let token = self.bearer().await?;
        let resp = self
            .http
            .delete(format!("{DRIVE_FILES_URL}/{id}"))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Drive delete failed: {e}"),
            })?;
        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::NOT_FOUND {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_err("delete", status, &body));
        }
        self.dir_cache.write().await.remove(path.as_str());
        Ok(())
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "Google Drive",
        })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let id = self.resolve_id(path).await?;
        let token = self.bearer().await?;
        let end = offset.saturating_add(len as u64).saturating_sub(1);
        let resp = self
            .http
            .get(format!("{DRIVE_FILES_URL}/{id}?alt=media"))
            .bearer_auth(&token)
            .header("Range", format!("bytes={offset}-{end}"))
            .send()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Drive read failed: {e}"),
            })?;
        if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok(Vec::new());
        }
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_err("read", status, &body));
        }
        Ok(resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default())
    }

    async fn write_chunk(&self, _path: &RemotePath, _offset: u64, _data: &[u8]) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "random write",
            protocol: "Google Drive",
        })
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let id = self.resolve_id(path).await?;
        let token = self.bearer().await?;
        let mut req = self
            .http
            .get(format!("{DRIVE_FILES_URL}/{id}?alt=media"))
            .bearer_auth(&token);
        if offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let resp = req.send().await.map_err(|e| CoreError::Connection {
            message: format!("Drive open_read failed: {e}"),
        })?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_err("open_read", status, &body));
        }
        Ok(Some(Box::new(DriveReader {
            resp,
            buf: Vec::new(),
            cursor: 0,
            eof: false,
        })))
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
        _resume: Option<&gravbay_core::MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if offset > 0 && !truncate {
            return Err(CoreError::Unsupported {
                operation: "resume upload",
                protocol: "Google Drive",
            });
        }
        let (parent_id, name) = self.resolve_parent_and_name(path).await?;
        let token = self.bearer().await?;
        let existing = find_child(&self.http, &token, &parent_id, &name, false)
            .await?
            .map(|f| f.id);
        let session_url = init_resumable_upload(
            &self.http,
            &token,
            &parent_id,
            &name,
            existing.as_deref(),
            total_size,
        )
        .await?;
        Ok(Some(Box::new(DriveWriter {
            http: self.http.clone(),
            session_url,
            buf: Vec::new(),
            sent: 0,
            total_size,
        })))
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    async fn storage_quota(&self) -> CoreResult<Option<StorageQuota>> {
        let token = self.bearer().await?;
        Ok(Some(fetch_quota(&self.http, &token).await?))
    }

    async fn close(&self) -> CoreResult<()> {
        self.connected.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_cache_is_bounded_and_preserves_root() {
        let mut cache = HashMap::new();
        cache.insert("/".to_string(), "root-id".to_string());
        for i in 0..MAX_DIR_CACHE_ENTRIES + 5 {
            cache_dir_id(
                &mut cache,
                "root-id",
                format!("/folder-{i}"),
                format!("id-{i}"),
            );
        }
        assert!(cache.len() <= MAX_DIR_CACHE_ENTRIES);
        assert_eq!(cache.get("/").map(String::as_str), Some("root-id"));
    }
}
