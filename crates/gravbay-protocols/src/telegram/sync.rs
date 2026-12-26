//! Low-CPU incremental message sync for oplog (`gravbay:op:v1`), `/Inbox`,
//! Forum topics, and contributor `gravbay:v1` messages without full history scans.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use grammers_client::media::Media;
use grammers_client::message::Message;
use grammers_client::Client;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreResult, SecretString};
use tokio::sync::Mutex;

use super::auth::map_inv_err;
use super::caption::parse_caption;
use super::caption_recovery::rebuild_index_from_history;
use super::index::{is_manifest_filename, DriveIndex};
use super::index_sql::{
    load_cached_state, save_full_state, save_topics, update_cursors_sql,
};
use super::oplog::{
    apply_oplog_to_index, apply_oplog_to_sql, compact_snapshot_to_telegram, is_oplog_message,
    parse_oplog_message, send_oplog_op, OplogOp, COMPACT_THRESHOLD,
};
use super::snapshot::{decode_snapshot_auto, write_snapshot_to_local_db};
use super::target::AccessRole;
use super::topics::{extract_topic_id, load_topics_from_telegram, TopicMap};
use super::transfer::with_flood_wait;

/// Summary returned after an incremental delta scan.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SyncReport {
    pub(super) added_managed: usize,
    pub(super) added_inbox: usize,
    pub(super) applied_ops: usize,
    pub(super) new_cursor: i32,
}

impl SyncReport {
    pub(super) const fn is_dirty(self) -> bool {
        self.added_managed > 0 || self.added_inbox > 0 || self.applied_ops > 0
    }
}

/// Combined index state returned by `load_and_sync_index`.
pub(super) struct LoadedIndex {
    pub(super) index: DriveIndex,
    pub(super) base_snapshot_msg_id: Option<i32>,
    pub(super) oplog_since_snapshot: usize,
    pub(super) topics: TopicMap,
}

/// Extract lightweight display name, byte size, and unix timestamp from supported media.
pub(super) fn extract_media_info(msg: &Message) -> Option<(String, u64, Option<i64>)> {
    let ts = msg.date().as_second();
    let media = msg.media()?;
    match media {
        Media::Document(doc) => {
            let raw_name = doc
                .name()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("file_{}", msg.id()));
            if is_manifest_filename(&raw_name) {
                return None;
            }
            let size = doc.size().unwrap_or(0) as u64;
            Some((raw_name, size, Some(ts)))
        }
        Media::Photo(photo) => {
            let date_tag = DateTime::<Utc>::from_timestamp(ts, 0)
                .map(|d| d.format("%Y%m%d").to_string())
                .unwrap_or_else(|| "unknown".to_string());
            let name = format!("photo_{date_tag}_{}.jpg", msg.id());
            let size = photo.size().unwrap_or(0) as u64;
            Some((name, size, Some(ts)))
        }
        _ => None,
    }
}

/// Fetch messages newer than `min_msg_id` and apply oplog deltas, captions, and direct media.
pub(super) async fn sync_incremental(
    client: &Client,
    peer: PeerRef,
    index: &mut DriveIndex,
    min_msg_id: i32,
    passphrase: Option<&SecretString>,
    topics: &TopicMap,
) -> CoreResult<SyncReport> {
    let mut report = SyncReport {
        new_cursor: min_msg_id.max(index.last_synced_msg_id),
        ..SyncReport::default()
    };
    let mut iter = client.iter_messages(peer).reverse(true).offset_id(min_msg_id);
    while let Some(msg) = iter.next().await.map_err(map_inv_err)? {
        let msg_id = msg.id();
        if msg_id > report.new_cursor {
            report.new_cursor = msg_id;
        }
        let sender_id = msg.sender_id().and_then(|id| id.bare_id());
        let text = msg.text();
        if let Some(op) = parse_oplog_message(text, passphrase) {
            apply_oplog_to_index(index, &op);
            report.applied_ops += 1;
            continue;
        }
        if is_oplog_message(text) {
            continue;
        }
        if let Some(meta) = parse_caption(text) {
            if index.merge_caption_part(msg_id, &meta, Some(msg.date().as_second()), sender_id) {
                report.added_managed += 1;
            }
            continue;
        }
        if index.has_message_id(msg_id) {
            continue;
        }
        if let Some((name, size, modified_unix)) = extract_media_info(&msg) {
            let topic_dir = extract_topic_id(&msg).and_then(|tid| topics.folder_for_id(tid));
            let inserted = if let Some(ref folder) = topic_dir {
                index.upsert_unmanaged_in_dir(folder, msg_id, &name, size, modified_unix, sender_id)
            } else {
                index.upsert_unmanaged_file(msg_id, &name, size, modified_unix, sender_id)
            };
            if inserted {
                report.added_inbox += 1;
            }
        }
    }
    if report.new_cursor > index.last_synced_msg_id {
        index.last_synced_msg_id = report.new_cursor;
    }
    Ok(report)
}

/// Load local SQLite cache, reconcile pinned snapshot (`.db.gz`/legacy), auto-recover if
/// missing, and replay incremental oplog + `/Inbox` messages.
#[allow(clippy::too_many_arguments)]
pub(super) async fn load_and_sync_index(
    client: &Client,
    peer: PeerRef,
    role: AccessRole,
    target_key: &str,
    db_path: &Path,
    passphrase: Option<&SecretString>,
    use_topics: bool,
) -> CoreResult<LoadedIndex> {
    let db_c = db_path.to_path_buf();
    let key_c = target_key.to_string();
    let cached = tokio::task::spawn_blocking(move || load_cached_state(&db_c, &key_c))
        .await
        .ok()
        .flatten();
    let had_cache = cached.is_some();

    let (mut index, mut base_snapshot_msg_id, mut oplog_pending, cached_topics) = match cached {
        Some(c) => (
            c.index,
            c.base_snapshot_msg_id,
            c.oplog_since_snapshot,
            c.topics,
        ),
        None => (DriveIndex::default(), None, 0, Vec::new()),
    };

    let mut topics = if use_topics {
        match load_topics_from_telegram(client, peer).await {
            Ok(pairs) => {
                let db_t = db_path.to_path_buf();
                let pairs_c = pairs.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = save_topics(&db_t, &pairs_c);
                })
                .await;
                TopicMap::from_pairs(pairs)
            }
            Err(_) => TopicMap::from_pairs(cached_topics),
        }
    } else {
        TopicMap::from_pairs(cached_topics)
    };

    let mut decoded_remote_snapshot = false;
    if let Ok(Some(pinned)) = with_flood_wait(|| client.get_pinned_message(peer)).await {
        let should_fetch = !had_cache || base_snapshot_msg_id != Some(pinned.id());
        if should_fetch {
            if let Some(media) = pinned.media() {
                let mut bytes = Vec::new();
                let mut iter = client.iter_download(&media);
                while let Ok(Some(chunk)) = iter.next().await {
                    bytes.extend_from_slice(&chunk);
                }
                if let Ok(decoded) = decode_snapshot_auto(&bytes, passphrase) {
                    let remote_newer = !had_cache
                        || decoded.index.last_synced_msg_id >= index.last_synced_msg_id
                        || decoded.index.files.len() > index.files.len();
                    if remote_newer {
                        let prev_cursor = index.last_synced_msg_id;
                        index = decoded.index.clone();
                        index.last_synced_msg_id = index.last_synced_msg_id.max(prev_cursor);
                        if !decoded.topics.is_empty() && !use_topics {
                            topics = TopicMap::from_pairs(decoded.topics.clone());
                        }
                        let db_w = db_path.to_path_buf();
                        let key_w = target_key.to_string();
                        let role_w = role.label().to_string();
                        let pid = Some(pinned.id());
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = write_snapshot_to_local_db(&db_w, &key_w, &role_w, pid, &decoded);
                        })
                        .await;
                        oplog_pending = 0;
                    }
                    base_snapshot_msg_id = Some(pinned.id());
                    decoded_remote_snapshot = true;
                }
            }
        }
    }

    if !had_cache && !decoded_remote_snapshot {
        let recovered = rebuild_index_from_history(client, peer, passphrase, &topics).await?;
        index = recovered;
        oplog_pending = 0;
        save_full_async(db_path, target_key, role.label(), base_snapshot_msg_id, 0, &index).await;
    } else {
        let min_id = index.last_synced_msg_id.max(base_snapshot_msg_id.unwrap_or(0));
        let report =
            sync_incremental(client, peer, &mut index, min_id, passphrase, &topics).await?;
        oplog_pending = oplog_pending.saturating_add(report.applied_ops);
        if report.is_dirty() || report.new_cursor > min_id {
            save_full_async(
                db_path,
                target_key,
                role.label(),
                base_snapshot_msg_id,
                oplog_pending,
                &index,
            )
            .await;
        }
        if oplog_pending >= COMPACT_THRESHOLD && role.can_manage_manifest() {
            let slot = Arc::new(Mutex::new(base_snapshot_msg_id));
            if let Ok(Some(new_id)) = compact_snapshot_to_telegram(
                client.clone(),
                peer,
                slot,
                db_path,
                target_key,
                role.label(),
                index.last_synced_msg_id,
                passphrase,
            )
            .await
            {
                base_snapshot_msg_id = Some(new_id);
                oplog_pending = 0;
            }
        }
    }

    Ok(LoadedIndex {
        index,
        base_snapshot_msg_id,
        oplog_since_snapshot: oplog_pending,
        topics,
    })
}

/// Emit one oplog delta to Telegram, update local SQLite incrementally, and compact if needed.
#[allow(clippy::too_many_arguments)]
pub(super) async fn emit_op_and_persist(
    client: Client,
    peer: PeerRef,
    role: AccessRole,
    msg_id_slot: Arc<Mutex<Option<i32>>>,
    db_path: &Path,
    target_key: &str,
    index: &Arc<Mutex<DriveIndex>>,
    op: OplogOp,
    pending_before: usize,
    passphrase: Option<&SecretString>,
) -> CoreResult<(usize, i32)> {
    let db_c = db_path.to_path_buf();
    let op_c = op.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = apply_oplog_to_sql(&db_c, &op_c);
    })
    .await;

    let mut pending = pending_before;
    let mut last_msg_id = index.lock().await.last_synced_msg_id;
    let can_send_op = role.can_manage_manifest() || matches!(op, OplogOp::Put { .. } | OplogOp::Remove { .. });
    let mut force_compact = false;
    if can_send_op {
        match send_oplog_op(&client, peer, &op, passphrase).await? {
            Some(op_id) => {
                pending = pending.saturating_add(1);
                last_msg_id = last_msg_id.max(op_id);
                index.lock().await.last_synced_msg_id = last_msg_id;
            }
            None => force_compact = true,
        }
    }

    let base_id = *msg_id_slot.lock().await;
    let db_u = db_path.to_path_buf();
    let key_u = target_key.to_string();
    let role_u = role.label().to_string();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = update_cursors_sql(&db_u, &key_u, &role_u, base_id, pending, last_msg_id);
    })
    .await;

    if (force_compact || pending >= COMPACT_THRESHOLD) && role.can_manage_manifest() {
        compact_snapshot_to_telegram(
            client,
            peer,
            msg_id_slot,
            db_path,
            target_key,
            role.label(),
            last_msg_id,
            passphrase,
        )
        .await?;
        pending = 0;
    }
    Ok((pending, last_msg_id))
}

pub(super) async fn save_full_async(
    db_path: &Path,
    target_key: &str,
    role_label: &str,
    base_snapshot_msg_id: Option<i32>,
    oplog_pending: usize,
    index: &DriveIndex,
) {
    let snap = index.clone();
    let db_c = db_path.to_path_buf();
    let key_c = target_key.to_string();
    let role_c = role_label.to_string();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = save_full_state(&db_c, &key_c, &role_c, base_snapshot_msg_id, oplog_pending, &snap);
    })
    .await;
}
