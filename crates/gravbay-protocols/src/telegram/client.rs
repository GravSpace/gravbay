//! Telegram Drive `RemoteFs` implementation backed by SQLite snapshot (`.db.gz`),
//! append-only oplog (`gravbay:op:v1`), caption recovery, and optional Forum Topics.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use grammers_session::types::PeerRef;
use gravbay_core::{
    AuthMethod, Bookmark, CoreError, CoreResult, FsCapabilities, MemberRole, MultipartResumeState,
    Permissions, RemoteAccessSnapshot, RemoteAccessSummary, RemoteEntry, RemoteFs,
    RemoteInviteLink, RemotePath, RemoteReader, RemoteWriter, SecretString, TelegramFormat,
};
use tokio::sync::Mutex;

use super::auth::{map_inv_err, session_file_path, RunningClient};
use super::caption_recovery::rebuild_index_from_history;
use super::gravspace_db::GravspaceCatalog;
use super::gravspace_sync::{load_gravspace_state, scan_gravspace_incremental, GravspaceRawWriter};
use super::index::{DriveFileMeta, DriveIndex, INBOX_DIR};
use super::index_cache::index_db_path;
use super::index_sql::save_topics;
use super::members;
use super::oplog::{compact_snapshot_to_telegram, OplogOp};
use super::reader::TelegramReader;
use super::sync::{emit_op_and_persist, load_and_sync_index, save_full_async, sync_incremental};
use super::target::{map_write_err, resolve_target, AccessRole, TargetKind};
use super::topics::{
    create_topic_on_telegram, delete_topic_on_telegram, first_path_segment,
    rename_topic_on_telegram, top_level_dir_name, TopicMap,
};
use super::transfer::TelegramWriter;

const LIST_SYNC_THROTTLE: Duration = Duration::from_secs(5);

/// Connected Telegram Drive client with oplog deltas, snapshots, recovery, and Forum Topics.
pub struct TelegramClient {
    running: RunningClient,
    peer: PeerRef,
    role: AccessRole,
    target_kind: TargetKind,
    display_id: Option<i64>,
    self_user_id: Option<i64>,
    target_key: String,
    db_path: PathBuf,
    index: Arc<Mutex<DriveIndex>>,
    manifest_msg_id: Arc<Mutex<Option<i32>>>,
    oplog_pending: Arc<AtomicUsize>,
    topics: Arc<Mutex<TopicMap>>,
    use_topics: bool,
    format: TelegramFormat,
    gravspace: Option<Arc<GravspaceCatalog>>,
    last_sync_at: Arc<Mutex<Instant>>,
    encryption_passphrase: Option<SecretString>,
    alive: Arc<AtomicBool>,
}

impl Drop for TelegramClient {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.running.stop();
    }
}

impl TelegramClient {
    /// Connect using an existing authorized session or return `CoreError::AuthRequired`.
    pub async fn connect(bookmark: &Bookmark, secret: Option<&SecretString>) -> CoreResult<Self> {
        let AuthMethod::Telegram {
            api_id,
            target,
            chat_id,
            encrypt_files,
            use_topics,
            format,
            ref gravspace_db_path,
        } = bookmark.auth
        else {
            return Err(CoreError::AuthFailed { target: bookmark.name.clone(), reason: "bookmark is missing Telegram api_id".to_string() });
        };
        if api_id <= 0 {
            return Err(CoreError::AuthFailed { target: bookmark.name.clone(), reason: "Telegram API ID must be a positive integer".to_string() });
        }
        let encryption_passphrase = if format == TelegramFormat::Gravspace {
            secret.filter(|s| !s.expose_secret().is_empty()).cloned()
        } else if encrypt_files {
            let Some(pass) = secret.filter(|s| !s.expose_secret().is_empty()) else {
                return Err(CoreError::AuthFailed {
                    target: bookmark.name.clone(),
                    reason: "encryption is enabled, but the passphrase is missing in the OS keychain; edit this bookmark to enter it".to_string(),
                });
            };
            Some(pass.clone())
        } else {
            None
        };
        let running = RunningClient::start(api_id, session_file_path(&bookmark.id))?;
        let authorized = running.client.is_authorized().await.map_err(|e| { running.stop(); map_inv_err(e) })?;
        if !authorized {
            running.stop();
            return Err(CoreError::AuthRequired { target: bookmark.name.clone(), reason: "sign in with your Telegram phone number and OTP code".to_string() });
        }
        let resolved = match resolve_target(&running.client, target, chat_id).await {
            Ok(r) => r,
            Err(err) => { running.stop(); return Err(err); }
        };
        let topics_active = format == TelegramFormat::Gravbay
            && use_topics && resolved.target_kind == TargetKind::Megagroup && resolved.is_forum;
        let db_path = index_db_path(&bookmark.id);
        let (index, base_mid, oplog_pending, topics, gravspace) = if format == TelegramFormat::Gravspace {
            let is_saved = resolved.target_kind == TargetKind::SavedMessages;
            let cat = match load_gravspace_state(&running.client, resolved.peer, gravspace_db_path.as_deref(), chat_id, is_saved).await {
                Ok(c) => c,
                Err(err) => { running.stop(); return Err(err); }
            };
            let idx = cat.index.clone();
            (idx, None, 0, TopicMap::default(), Some(Arc::new(cat)))
        } else {
            let loaded = match load_and_sync_index(&running.client, resolved.peer, resolved.role, &resolved.target_key, &db_path, encryption_passphrase.as_ref(), topics_active).await {
                Ok(l) => l,
                Err(err) => { running.stop(); return Err(err); }
            };
            (loaded.index, loaded.base_snapshot_msg_id, loaded.oplog_since_snapshot, loaded.topics, None)
        };
        let _ = running.session.persist();
        Ok(Self {
            running, peer: resolved.peer, role: resolved.role, target_kind: resolved.target_kind,
            display_id: resolved.display_id, self_user_id: resolved.self_user_id, target_key: resolved.target_key,
            db_path, index: Arc::new(Mutex::new(index)), manifest_msg_id: Arc::new(Mutex::new(base_mid)),
            oplog_pending: Arc::new(AtomicUsize::new(oplog_pending)), topics: Arc::new(Mutex::new(topics)),
            use_topics: topics_active, format, gravspace, last_sync_at: Arc::new(Mutex::new(Instant::now())),
            encryption_passphrase, alive: Arc::new(AtomicBool::new(true)),
        })
    }

    async fn emit_op(&self, op: OplogOp) -> CoreResult<()> {
        let before = self.oplog_pending.load(Ordering::Acquire);
        let (pending, _) = emit_op_and_persist(
            self.running.client.clone(),
            self.peer,
            self.role,
            Arc::clone(&self.manifest_msg_id),
            &self.db_path,
            &self.target_key,
            &self.index,
            op,
            before,
            self.encryption_passphrase.as_ref(),
        )
        .await?;
        self.oplog_pending.store(pending, Ordering::Release);
        Ok(())
    }

    async fn ensure_topic_for_title(&self, title: &str) -> Option<i32> {
        if !self.use_topics {
            return None;
        }
        if let Some(id) = self.topics.lock().await.id_for_title(title) {
            return Some(id);
        }
        if !self.role.can_manage_manifest() {
            return None;
        }
        let created_id = create_topic_on_telegram(&self.running.client, self.peer, title)
            .await
            .ok()
            .flatten()?;
        let pairs = {
            let mut t = self.topics.lock().await;
            t.insert(created_id, title.to_string());
            t.to_pairs()
        };
        let db_c = self.db_path.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = save_topics(&db_c, &pairs);
        })
        .await;
        Some(created_id)
    }

    async fn maybe_sync_incremental(&self) {
        {
            let mut last = self.last_sync_at.lock().await;
            if last.elapsed() < LIST_SYNC_THROTTLE {
                return;
            }
            *last = Instant::now();
        }
        let cursor = self.index.lock().await.last_synced_msg_id;
        let mut idx = self.index.lock().await.clone();
        if self.format == TelegramFormat::Gravspace {
            if let Ok(next) = scan_gravspace_incremental(&self.running.client, self.peer, &mut idx, cursor).await {
                if next > cursor { *self.index.lock().await = idx; }
            }
            return;
        }
        let topics = self.topics.lock().await.clone();
        let Ok(report) = sync_incremental(
            &self.running.client,
            self.peer,
            &mut idx,
            cursor,
            self.encryption_passphrase.as_ref(),
            &topics,
        )
        .await
        else {
            return;
        };
        if report.is_dirty() || report.new_cursor > cursor {
            *self.index.lock().await = idx.clone();
            let pending = self
                .oplog_pending
                .fetch_add(report.applied_ops, Ordering::AcqRel)
                .saturating_add(report.applied_ops);
            let mid = *self.manifest_msg_id.lock().await;
            save_full_async(
                &self.db_path,
                &self.target_key,
                self.role.label(),
                mid,
                pending,
                &idx,
            )
            .await;
        }
    }
}

#[async_trait]
impl RemoteFs for TelegramClient {
    fn protocol_name(&self) -> &'static str {
        "Telegram"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: false,
            supports_rename: self.format == TelegramFormat::Gravbay && self.role.can_manage_manifest(),
            supports_write: self.role.can_write(),
        }
    }

    fn is_connected(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        if path.is_root() || path.as_str() == INBOX_DIR || (self.use_topics && top_level_dir_name(path.as_str()).is_some()) {
            self.maybe_sync_incremental().await;
        }
        self.index.lock().await.list(path)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        self.index.lock().await.stat(path)
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        if self.format == TelegramFormat::Gravspace {
            return Err(CoreError::Unsupported { operation: "mkdir", protocol: "Telegram (Gravspace)" });
        }
        if !self.role.can_manage_manifest() {
            return Err(CoreError::PermissionDenied { path: path.as_str().to_string() });
        }
        self.index.lock().await.mkdir(path);
        if let Some(title) = top_level_dir_name(path.as_str()) {
            let _ = self.ensure_topic_for_title(title).await;
        }
        self.emit_op(OplogOp::Mkdir { path: path.as_str().to_string() }).await
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        if self.format == TelegramFormat::Gravspace {
            return Err(CoreError::Unsupported { operation: "rename", protocol: "Telegram (Gravspace)" });
        }
        if !self.role.can_manage_manifest() {
            return Err(CoreError::PermissionDenied { path: from.as_str().to_string() });
        }
        self.index.lock().await.rename(from, to)?;
        if self.use_topics {
            if let (Some(old_t), Some(new_t)) = (top_level_dir_name(from.as_str()), top_level_dir_name(to.as_str())) {
                let topic_id = self.topics.lock().await.rename_title(old_t, new_t);
                if let Some(tid) = topic_id {
                    let _ = rename_topic_on_telegram(&self.running.client, self.peer, tid, new_t).await;
                    let pairs = self.topics.lock().await.to_pairs();
                    let db_c = self.db_path.clone();
                    let _ = tokio::task::spawn_blocking(move || { let _ = save_topics(&db_c, &pairs); }).await;
                }
            }
        }
        self.emit_op(OplogOp::Rename { from: from.as_str().to_string(), to: to.as_str().to_string() }).await
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        if self.format == TelegramFormat::Gravspace {
            return Err(CoreError::Unsupported { operation: "delete", protocol: "Telegram (Gravspace)" });
        }
        if !self.role.can_write() {
            return Err(CoreError::PermissionDenied { path: path.as_str().to_string() });
        }
        let ids = {
            let mut idx = self.index.lock().await;
            if let Some(meta) = idx.files.get(path.as_str()) {
                if !self.role.can_delete_part(meta.sender_id, meta.unmanaged) {
                    return Err(CoreError::PermissionDenied { path: path.as_str().to_string() });
                }
            } else if !self.role.can_manage_manifest() {
                return Err(CoreError::PermissionDenied { path: path.as_str().to_string() });
            }
            idx.remove(path, recursive)?
        };
        if recursive && self.use_topics && self.role.can_manage_manifest() {
            if let Some(title) = top_level_dir_name(path.as_str()) {
                if let Some(tid) = self.topics.lock().await.remove_by_title(title) {
                    let _ = delete_topic_on_telegram(&self.running.client, self.peer, tid).await;
                    let pairs = self.topics.lock().await.to_pairs();
                    let db_c = self.db_path.clone();
                    let _ = tokio::task::spawn_blocking(move || { let _ = save_topics(&db_c, &pairs); }).await;
                }
            }
        }
        if !ids.is_empty() {
            self.running.client.delete_messages(self.peer, &ids).await.map_err(|e| map_write_err(path.as_str(), e))?;
        }
        self.emit_op(OplogOp::Remove { path: path.as_str().to_string(), recursive }).await
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported { operation: "chmod", protocol: "Telegram" })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let parts = self.index.lock().await.files.get(path.as_str()).map(|f| f.parts.clone())
            .ok_or_else(|| CoreError::NotFound { path: path.as_str().to_string() })?;
        let mut reader = TelegramReader::open(self.running.client.clone(), self.peer, parts, offset, self.encryption_passphrase.clone(), self.gravspace.clone());
        reader.read_next(len).await
    }

    async fn write_chunk(&self, _path: &RemotePath, _offset: u64, _data: &[u8]) -> CoreResult<()> {
        Err(CoreError::Unsupported { operation: "random-offset write", protocol: "Telegram" })
    }

    async fn open_read(&self, path: &RemotePath, offset: u64) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let parts = self.index.lock().await.files.get(path.as_str()).map(|f| f.parts.clone())
            .ok_or_else(|| CoreError::NotFound { path: path.as_str().to_string() })?;
        Ok(Some(Box::new(TelegramReader::open(self.running.client.clone(), self.peer, parts, offset, self.encryption_passphrase.clone(), self.gravspace.clone()))))
    }

    async fn open_write(&self, path: &RemotePath, offset: u64, truncate: bool) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        self.open_write_sized(path, offset, truncate, None, None).await
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
        _resume: Option<&MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if !self.role.can_write() {
            return Err(CoreError::PermissionDenied { path: path.as_str().to_string() });
        }
        if offset > 0 {
            return Err(CoreError::Unsupported { operation: "upload resume", protocol: "Telegram" });
        }
        if self.format == TelegramFormat::Gravspace {
            return Ok(Some(Box::new(GravspaceRawWriter::new(self.running.client.clone(), self.peer, path.file_name().to_string(), Arc::clone(&self.index))?)));
        }
        let topic_id = if let Some(seg) = first_path_segment(path.as_str()) {
            self.ensure_topic_for_title(seg).await
        } else {
            None
        };
        let (c, peer, role, idx, slot, db_path, target_key, pending_arc, pass_c, remote_p) = (
            self.running.client.clone(), self.peer, self.role, Arc::clone(&self.index),
            Arc::clone(&self.manifest_msg_id), self.db_path.clone(), self.target_key.clone(),
            Arc::clone(&self.oplog_pending), self.encryption_passphrase.clone(), path.as_str().to_string(),
        );
        let on_finish = Arc::new(move |meta: DriveFileMeta, old_ids: Vec<i32>| {
            let (c, idx, slot, db, key, p_arc, pass, rp) = (
                c.clone(), Arc::clone(&idx), Arc::clone(&slot), db_path.clone(),
                target_key.clone(), Arc::clone(&pending_arc), pass_c.clone(), remote_p.clone(),
            );
            Box::pin(async move {
                if role.can_manage_manifest() && !old_ids.is_empty() {
                    let _ = c.delete_messages(peer, &old_ids).await;
                }
                let op = OplogOp::Put {
                    path: rp, size: meta.size, modified_unix: meta.modified_unix,
                    parts: meta.parts, sender_id: meta.sender_id, topic_id,
                };
                let before = p_arc.load(Ordering::Acquire);
                let (next_pending, _) = emit_op_and_persist(
                    c, peer, role, slot, &db, &key, &idx, op, before, pass.as_ref(),
                ).await?;
                p_arc.store(next_pending, Ordering::Release);
                Ok(())
            }) as std::pin::Pin<Box<dyn std::future::Future<Output = CoreResult<()>> + Send>>
        });
        Ok(Some(Box::new(TelegramWriter::new(
            self.running.client.clone(), self.peer, path.as_str().to_string(),
            path.file_name().to_string(), total_size, Arc::clone(&self.index), on_finish,
            self.encryption_passphrase.clone(), self.self_user_id.or_else(|| self.role.self_user_id()), topic_id,
        ))))
    }

    fn access_summary(&self) -> Option<RemoteAccessSummary> {
        let mut s = members::build_access_summary(self.target_kind, self.role, self.display_id);
        s.oplog_pending = Some(self.oplog_pending.load(Ordering::Acquire));
        Some(s)
    }

    async fn load_access_snapshot(&self) -> CoreResult<RemoteAccessSnapshot> {
        members::load_access_snapshot(&self.running.client, self.peer, self.target_kind, self.role, self.self_user_id, self.display_id).await
    }

    async fn create_invite_link(&self, title: Option<String>) -> CoreResult<RemoteInviteLink> {
        members::create_invite_link(&self.running.client, self.peer, title).await
    }

    async fn revoke_invite_link(&self, link: &str) -> CoreResult<()> {
        members::revoke_invite_link(&self.running.client, self.peer, link).await
    }

    async fn invite_member(&self, username: &str) -> CoreResult<()> {
        members::invite_member_by_username(&self.running.client, self.peer, username).await
    }

    async fn set_member_role(&self, user_id: i64, access_hash: Option<i64>, role: MemberRole) -> CoreResult<()> {
        members::set_member_role(&self.running.client, self.peer, self.target_kind, user_id, access_hash, role).await
    }

    async fn set_default_upload(&self, allow_upload: bool) -> CoreResult<()> {
        members::set_default_upload(&self.running.client, self.peer, allow_upload).await
    }

    async fn compact_index(&self) -> CoreResult<()> {
        if self.format == TelegramFormat::Gravspace {
            return Err(CoreError::Unsupported { operation: "compact index", protocol: "Telegram (Gravspace)" });
        }
        if !self.role.can_manage_manifest() {
            return Err(CoreError::PermissionDenied { path: "/".to_string() });
        }
        let last_id = self.index.lock().await.last_synced_msg_id;
        compact_snapshot_to_telegram(
            self.running.client.clone(), self.peer, Arc::clone(&self.manifest_msg_id),
            &self.db_path, &self.target_key, self.role.label(), last_id, self.encryption_passphrase.as_ref(),
        ).await?;
        self.oplog_pending.store(0, Ordering::Release);
        Ok(())
    }

    async fn rebuild_index_from_captions(&self) -> CoreResult<()> {
        if self.format == TelegramFormat::Gravspace {
            return Err(CoreError::Unsupported { operation: "rebuild index", protocol: "Telegram (Gravspace)" });
        }
        let topics = self.topics.lock().await.clone();
        let recovered = rebuild_index_from_history(&self.running.client, self.peer, self.encryption_passphrase.as_ref(), &topics).await?;
        *self.index.lock().await = recovered.clone();
        let mid = *self.manifest_msg_id.lock().await;
        save_full_async(&self.db_path, &self.target_key, self.role.label(), mid, 0, &recovered).await;
        self.oplog_pending.store(0, Ordering::Release);
        if self.role.can_manage_manifest() {
            self.compact_index().await?;
        }
        Ok(())
    }

    async fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<RemoteEntry>> {
        super::index_search::search_cached_files(&self.db_path, query, limit)
    }

    async fn close(&self) -> CoreResult<()> {
        self.alive.store(false, Ordering::Release);
        if self.format == TelegramFormat::Gravbay {
            let idx = self.index.lock().await.clone();
            let mid = *self.manifest_msg_id.lock().await;
            let pending = self.oplog_pending.load(Ordering::Acquire);
            save_full_async(&self.db_path, &self.target_key, self.role.label(), mid, pending, &idx).await;
        }
        let _ = self.running.session.persist();
        self.running.stop();
        Ok(())
    }
}
