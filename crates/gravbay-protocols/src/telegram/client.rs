//! Telegram Drive `RemoteFs` implementation backed by a private MTProto channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use grammers_client::message::InputMessage;
use grammers_client::peer::Peer;
use grammers_client::Client;
use grammers_session::types::{PeerAuth, PeerId, PeerRef};
use grammers_tl_types as tl;
use gravbay_core::{
    AuthMethod, Bookmark, CoreError, CoreResult, FsCapabilities, MultipartResumeState, Permissions,
    RemoteEntry, RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString,
};
use tokio::sync::Mutex;

use super::auth::{map_inv_err, session_file_path, RunningClient};
use super::index::{DriveIndex, MANIFEST_FILENAME};
use super::transfer::{with_flood_wait, TelegramReader, TelegramWriter};

const DEFAULT_CHANNEL_TITLE: &str = "Gravbay Drive";

/// Connected Telegram Drive client using a private channel + pinned JSON manifest.
pub struct TelegramClient {
    running: RunningClient,
    peer: PeerRef,
    index: Arc<Mutex<DriveIndex>>,
    manifest_msg_id: Arc<Mutex<Option<i32>>>,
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
    pub async fn connect(bookmark: &Bookmark, _secret: Option<&SecretString>) -> CoreResult<Self> {
        let AuthMethod::Telegram { api_id, chat_id } = bookmark.auth else {
            return Err(CoreError::AuthFailed {
                target: bookmark.name.clone(),
                reason: "bookmark is missing Telegram api_id".to_string(),
            });
        };
        if api_id <= 0 {
            return Err(CoreError::AuthFailed {
                target: bookmark.name.clone(),
                reason: "Telegram API ID must be a positive integer".to_string(),
            });
        }
        let running = RunningClient::start(api_id, session_file_path(&bookmark.id))?;
        let authorized = running.client.is_authorized().await.map_err(|e| {
            running.stop();
            map_inv_err(e)
        })?;
        if !authorized {
            running.stop();
            return Err(CoreError::AuthRequired {
                target: bookmark.name.clone(),
                reason: "sign in with your Telegram phone number and OTP code".to_string(),
            });
        }

        let peer = match resolve_or_create_channel(&running.client, chat_id).await {
            Ok(p) => p,
            Err(err) => {
                running.stop();
                return Err(err);
            }
        };
        let (index, manifest_msg_id) = match load_or_rebuild_index(&running.client, peer).await {
            Ok(pair) => pair,
            Err(err) => {
                running.stop();
                return Err(err);
            }
        };
        let _ = running.session.persist();

        Ok(Self {
            running,
            peer,
            index: Arc::new(Mutex::new(index)),
            manifest_msg_id: Arc::new(Mutex::new(manifest_msg_id)),
            alive: Arc::new(AtomicBool::new(true)),
        })
    }

    async fn persist_manifest(&self) -> CoreResult<()> {
        let json = {
            let idx = self.index.lock().await;
            idx.to_json()?
        };
        sync_manifest_message(
            self.running.client.clone(),
            self.peer,
            Arc::clone(&self.manifest_msg_id),
            json,
        )
        .await
    }
}

async fn resolve_or_create_channel(client: &Client, target_id: Option<i64>) -> CoreResult<PeerRef> {
    let mut dialogs = client.iter_dialogs();
    while let Some(dialog) = dialogs.next().await.map_err(map_inv_err)? {
        if let Peer::Channel(ch) = dialog.peer() {
            if let Some(id) = target_id {
                if ch.id().bare_id() == Some(id.abs()) || ch.id().bot_api_dialog_id() == Some(id) {
                    return Ok(dialog.peer_ref());
                }
            } else if ch.title().eq_ignore_ascii_case(DEFAULT_CHANNEL_TITLE) {
                return Ok(dialog.peer_ref());
            }
        }
    }
    if target_id.is_some() {
        return Err(CoreError::NotFound {
            path: format!("Telegram channel {:?}", target_id),
        });
    }
    let req = tl::functions::channels::CreateChannel {
        broadcast: true,
        megagroup: false,
        for_import: false,
        forum: false,
        title: DEFAULT_CHANNEL_TITLE.to_string(),
        about: "Gravbay cloud storage drive (managed automatically)".to_string(),
        geo_point: None,
        address: None,
        ttl_period: None,
    };
    let updates = with_flood_wait(|| client.invoke(&req)).await?;
    extract_created_channel_ref(updates)
}

fn extract_created_channel_ref(updates: tl::enums::Updates) -> CoreResult<PeerRef> {
    let chats = match updates {
        tl::enums::Updates::Updates(u) => u.chats,
        tl::enums::Updates::Combined(u) => u.chats,
        _ => Vec::new(),
    };
    for chat in chats {
        if let tl::enums::Chat::Channel(ch) = chat {
            if let (Some(id), Some(access_hash)) = (PeerId::channel(ch.id), ch.access_hash) {
                return Ok(PeerRef {
                    id,
                    auth: PeerAuth::from_hash(access_hash),
                });
            }
        }
    }
    Err(CoreError::Connection {
        message: "Telegram created channel but returned no access hash".to_string(),
    })
}

async fn load_or_rebuild_index(
    client: &Client,
    peer: PeerRef,
) -> CoreResult<(DriveIndex, Option<i32>)> {
    if let Ok(Some(pinned)) = with_flood_wait(|| client.get_pinned_message(peer)).await {
        if let Some(media) = pinned.media() {
            let mut bytes = Vec::new();
            let mut iter = client.iter_download(&media);
            while let Ok(Some(chunk)) = iter.next().await {
                bytes.extend_from_slice(&chunk);
            }
            if let Ok(idx) = DriveIndex::from_json(&bytes) {
                return Ok((idx, Some(pinned.id())));
            }
        }
    }
    let mut captions = Vec::new();
    let mut msgs = client.iter_messages(peer);
    while let Some(msg) = msgs.next().await.map_err(map_inv_err)? {
        let text = msg.text();
        if super::caption::parse_caption(text).is_some() {
            captions.push((msg.id(), text.to_string()));
        }
    }
    Ok((DriveIndex::rebuild_from_captions(&captions), None))
}

async fn sync_manifest_message(
    client: Client,
    peer: PeerRef,
    msg_id_slot: Arc<Mutex<Option<i32>>>,
    json: Vec<u8>,
) -> CoreResult<()> {
    let mut cursor = std::io::Cursor::new(json.clone());
    let uploaded = client
        .upload_stream(&mut cursor, json.len(), MANIFEST_FILENAME.to_string())
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("failed to upload Telegram Drive manifest: {e}"),
        })?;
    let existing = *msg_id_slot.lock().await;
    if let Some(id) = existing {
        let edit = with_flood_wait(|| {
            let input = InputMessage::new()
                .text("Gravbay Drive index (do not delete)")
                .document(uploaded.clone());
            client.edit_message(peer, id, input)
        })
        .await;
        if edit.is_ok() {
            return Ok(());
        }
    }
    let sent = with_flood_wait(|| {
        let input = InputMessage::new()
            .text("Gravbay Drive index (do not delete)")
            .document(uploaded.clone());
        client.send_message(peer, input)
    })
    .await?;
    let _ = sent.pin().await;
    *msg_id_slot.lock().await = Some(sent.id());
    Ok(())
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
            supports_rename: true,
        }
    }

    fn is_connected(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        self.index.lock().await.list(path)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        self.index.lock().await.stat(path)
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        self.index.lock().await.mkdir(path);
        self.persist_manifest().await
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        self.index.lock().await.rename(from, to)?;
        self.persist_manifest().await
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let ids = self.index.lock().await.remove(path, recursive)?;
        if !ids.is_empty() {
            let _ = self.running.client.delete_messages(self.peer, &ids).await;
        }
        self.persist_manifest().await
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "Telegram",
        })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let parts = self
            .index
            .lock()
            .await
            .files
            .get(path.as_str())
            .map(|f| f.parts.clone())
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        let mut reader =
            TelegramReader::open(self.running.client.clone(), self.peer, parts, offset);
        reader.read_next(len).await
    }

    async fn write_chunk(&self, _path: &RemotePath, _offset: u64, _data: &[u8]) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "random-offset write",
            protocol: "Telegram",
        })
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let parts = self
            .index
            .lock()
            .await
            .files
            .get(path.as_str())
            .map(|f| f.parts.clone())
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        let reader = TelegramReader::open(self.running.client.clone(), self.peer, parts, offset);
        Ok(Some(Box::new(reader)))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        self.open_write_sized(path, offset, truncate, None, None)
            .await
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        offset: u64,
        _truncate: bool,
        _resume: Option<&MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        if offset > 0 {
            return Err(CoreError::Unsupported {
                operation: "upload resume",
                protocol: "Telegram",
            });
        }
        let client = self.running.client.clone();
        let peer = self.peer;
        let idx = Arc::clone(&self.index);
        let msg_id_slot = Arc::clone(&self.manifest_msg_id);
        let on_finish = Arc::new(move |_meta, old_ids: Vec<i32>| {
            let c = client.clone();
            let idx_c = Arc::clone(&idx);
            let slot_c = Arc::clone(&msg_id_slot);
            Box::pin(async move {
                if !old_ids.is_empty() {
                    let _ = c.delete_messages(peer, &old_ids).await;
                }
                let json = idx_c.lock().await.to_json()?;
                sync_manifest_message(c, peer, slot_c, json).await
            })
                as std::pin::Pin<Box<dyn std::future::Future<Output = CoreResult<()>> + Send>>
        });
        let writer = TelegramWriter::new(
            self.running.client.clone(),
            self.peer,
            path.as_str().to_string(),
            path.file_name().to_string(),
            total_size,
            Arc::clone(&self.index),
            on_finish,
        );
        Ok(Some(Box::new(writer)))
    }

    async fn close(&self) -> CoreResult<()> {
        self.alive.store(false, Ordering::Release);
        let _ = self.running.session.persist();
        self.running.stop();
        Ok(())
    }
}
