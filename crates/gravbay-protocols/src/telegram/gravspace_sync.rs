//! Channel scanning and raw unmanaged upload helper for `storage-object` (`gravspace`) mode.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use grammers_client::message::InputMessage;
use grammers_client::Client;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreError, CoreResult, RemotePath, RemoteWriter};
use tokio::fs::{self, File};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::auth::map_inv_err;
use super::gravspace::{
    is_gravspace_manifest_caption, is_gravspace_manifest_filename, merge_gravspace_part,
    normalize_virtual_path, parse_gravspace_caption, parse_gravspace_manifest_json,
};
use super::gravspace_db::{load_gravspace_catalog, GravspaceCatalog};
use super::index::{DriveFileMeta, DriveIndex, DrivePart, INBOX_DIR};
use super::sync::extract_media_info;

/// Load `storage-object` catalog (from optional `telegram.db` read-only) and scan channel messages.
pub(super) async fn load_gravspace_state(
    client: &Client,
    peer: PeerRef,
    db_path: Option<&Path>,
    channel_id: Option<i64>,
    is_saved: bool,
) -> CoreResult<GravspaceCatalog> {
    let mut catalog = if let Some(path) = db_path {
        let p = path.to_path_buf();
        tokio::task::spawn_blocking(move || load_gravspace_catalog(&p, channel_id, is_saved))
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Gravspace DB loader failed: {e}"),
            })??
    } else {
        GravspaceCatalog::default()
    };
    scan_gravspace_incremental(client, peer, &mut catalog.index, 0).await?;
    Ok(catalog)
}

/// Incrementally scan `gravspace:*` parts and direct uploads without writing any remote index.
pub(super) async fn scan_gravspace_incremental(
    client: &Client,
    peer: PeerRef,
    index: &mut DriveIndex,
    min_msg_id: i32,
) -> CoreResult<i32> {
    let mut cursor = min_msg_id.max(index.last_synced_msg_id);
    let mut iter = client.iter_messages(peer).reverse(true).offset_id(min_msg_id);
    while let Some(msg) = iter.next().await.map_err(map_inv_err)? {
        let msg_id = msg.id();
        if msg_id > cursor {
            cursor = msg_id;
        }
        let text = msg.text();
        let Some((name, size, modified_unix)) = extract_media_info(&msg) else {
            continue;
        };
        if is_gravspace_manifest_caption(text) || is_gravspace_manifest_filename(&name) {
            if !name.to_ascii_lowercase().ends_with(".enc") {
                if let Some(media) = msg.media() {
                    let mut raw = Vec::new();
                    let mut dl = client.iter_download(&media);
                    while let Ok(Some(chunk)) = dl.next().await {
                        raw.extend_from_slice(&chunk);
                    }
                    if let Some(m) = parse_gravspace_manifest_json(&raw).filter(|m| !m.is_encrypted) {
                        let vpath = normalize_virtual_path(&m.virtual_path);
                        let mut parts: Vec<DrivePart> = m
                            .parts
                            .into_iter()
                            .filter_map(|p| {
                                i32::try_from(p.telegram_message_id).ok().map(|mid| DrivePart {
                                    index: u32::from(p.part_index),
                                    message_id: mid,
                                    size: p.plaintext_size,
                                })
                            })
                            .collect();
                        parts.sort_by_key(|p| p.index);
                        if !parts.is_empty() && !index.files.contains_key(&vpath) {
                            if let Ok(rp) = RemotePath::parse(&vpath) {
                                index.ensure_parents(&rp);
                            }
                            index.files.insert(
                                vpath,
                                DriveFileMeta {
                                    size: m.plaintext_size,
                                    modified_unix,
                                    parts,
                                    unmanaged: false,
                                    sender_id: None,
                                },
                            );
                            index.rebuild_runtime_indexes();
                        }
                    }
                }
            }
            continue;
        }
        if let Some(caption) = parse_gravspace_caption(text) {
            if !index.has_message_id(msg_id) {
                merge_gravspace_part(index, &caption, msg_id, &name, size, modified_unix);
            }
            continue;
        }
        if !index.has_message_id(msg_id) {
            index.upsert_unmanaged_file(msg_id, &name, size, modified_unix, None);
        }
    }
    if cursor > index.last_synced_msg_id {
        index.last_synced_msg_id = cursor;
    }
    Ok(cursor)
}

/// Unmanaged raw writer for `Gravspace` mode: uploads plain Telegram documents with NO
/// `gravbay:v1` caption and NO pinned manifest/oplog writes so `storage-object`'s `direct_sync` picks them up.
pub(super) struct GravspaceRawWriter {
    client: Client,
    peer: PeerRef,
    file_name: String,
    index: Arc<Mutex<DriveIndex>>,
    tmp_path: PathBuf,
    file: Option<File>,
    written: u64,
}

impl GravspaceRawWriter {
    pub(super) fn new(
        client: Client,
        peer: PeerRef,
        file_name: String,
        index: Arc<Mutex<DriveIndex>>,
    ) -> CoreResult<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = std::env::temp_dir().join(format!("gravbay-gs-up-{stamp}.tmp"));
        Ok(Self {
            client,
            peer,
            file_name,
            index,
            tmp_path,
            file: None,
            written: 0,
        })
    }
}

#[async_trait]
impl RemoteWriter for GravspaceRawWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        if self.file.is_none() {
            let f = File::create(&self.tmp_path)
                .await
                .map_err(|e| CoreError::Connection {
                    message: format!("failed to spool raw upload: {e}"),
                })?;
            self.file = Some(f);
        }
        if let Some(f) = self.file.as_mut() {
            f.write_all(data).await.map_err(|e| CoreError::Connection {
                message: format!("failed to write spool file: {e}"),
            })?;
            self.written = self.written.saturating_add(data.len() as u64);
        }
        Ok(())
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        let mut upload_len = self.written;
        if let Some(mut f) = self.file.take() {
            f.flush().await.map_err(|e| CoreError::Connection {
                message: format!("failed to flush spool file: {e}"),
            })?;
        } else {
            upload_len = 0;
            File::create(&self.tmp_path).await.map_err(|e| CoreError::Connection {
                message: format!("failed to create empty spool file: {e}"),
            })?;
        }
        let mut reader = File::open(&self.tmp_path).await.map_err(|e| CoreError::Connection {
            message: format!("failed to reopen spool file: {e}"),
        })?;
        reader.seek(std::io::SeekFrom::Start(0)).await.map_err(|e| CoreError::Connection {
            message: format!("failed to seek spool file: {e}"),
        })?;
        let uploaded = self
            .client
            .upload_stream(&mut reader, upload_len as usize, self.file_name.clone())
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Telegram upload failed for {}: {e}", self.file_name),
            })?;
        let _ = fs::remove_file(&self.tmp_path).await;
        let msg = InputMessage::new()
            .document(uploaded)
            .text("")
            .mime_type("application/octet-stream");
        let sent = self
            .client
            .send_message(self.peer, msg)
            .await
            .map_err(map_inv_err)?;
        let ts = chrono::Utc::now().timestamp();
        let path = format!("{INBOX_DIR}/{}", self.file_name);
        let mut idx = self.index.lock().await;
        if let Ok(rp) = RemotePath::parse(&path) {
            idx.ensure_parents(&rp);
        }
        idx.files.insert(
            path,
            DriveFileMeta {
                size: self.written,
                modified_unix: Some(ts),
                parts: vec![DrivePart {
                    index: 0,
                    message_id: sent.id(),
                    size: self.written,
                }],
                unmanaged: true,
                sender_id: None,
            },
        );
        idx.rebuild_runtime_indexes();
        Ok(())
    }
}
