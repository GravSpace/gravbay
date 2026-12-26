//! Append-only oplog (`gravbay:op:v1`) with optional `GBE1` encryption and compaction.

use std::path::Path;
use std::sync::Arc;

use grammers_client::message::InputMessage;
use grammers_client::Client;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreError, CoreResult, RemotePath, SecretString};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::crypto::{decrypt_all_bytes, encrypt_bytes};
use super::index::{DriveFileMeta, DriveIndex, DrivePart};
use super::index_sql::{
    apply_mkdir_sql, apply_remove_sql, apply_rename_sql, apply_upsert_file_sql,
    update_cursors_sql,
};
use super::snapshot::{export_snapshot_db_gz, snapshot_filename};
use super::transfer::with_flood_wait;

pub(super) const OPLOG_PREFIX: &str = "gravbay:op:v1 ";
pub(super) const OPLOG_ENC_PREFIX: &str = "gravbay:op:v1:enc ";
pub(super) const COMPACT_THRESHOLD: usize = 100;
const MAX_OPLOG_MESSAGE_BYTES: usize = 3900;

/// Single incremental filesystem mutation recorded in Telegram chat history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum OplogOp {
    Mkdir {
        path: String,
    },
    Put {
        path: String,
        size: u64,
        #[serde(default)]
        modified_unix: Option<i64>,
        parts: Vec<DrivePart>,
        #[serde(default)]
        sender_id: Option<i64>,
        #[serde(default)]
        topic_id: Option<i32>,
    },
    Rename {
        from: String,
        to: String,
    },
    Remove {
        path: String,
        #[serde(default)]
        recursive: bool,
    },
}

/// Format an oplog mutation message (returns `Ok(None)` if it exceeds Telegram's safe size).
pub(super) fn format_oplog_message(
    op: &OplogOp,
    passphrase: Option<&SecretString>,
) -> CoreResult<Option<String>> {
    let raw = serde_json::to_vec(op).map_err(|e| CoreError::Connection {
        message: format!("failed to serialize oplog entry: {e}"),
    })?;
    let msg = if let Some(pass) = passphrase {
        let encrypted = encrypt_bytes(&raw, pass)?;
        format!("{OPLOG_ENC_PREFIX}{}", encode_hex(&encrypted))
    } else {
        let json = String::from_utf8(raw).map_err(|e| CoreError::Connection {
            message: format!("oplog utf-8 error: {e}"),
        })?;
        format!("{OPLOG_PREFIX}{json}")
    };
    if msg.len() > MAX_OPLOG_MESSAGE_BYTES {
        Ok(None)
    } else {
        Ok(Some(msg))
    }
}

/// Parse a plaintext or `GBE1`-encrypted `gravbay:op:v1` message.
pub(super) fn parse_oplog_message(
    text: &str,
    passphrase: Option<&SecretString>,
) -> Option<OplogOp> {
    let trimmed = text.trim();
    if let Some(hex_body) = trimmed.strip_prefix(OPLOG_ENC_PREFIX) {
        let pass = passphrase?;
        let ct = decode_hex(hex_body.trim())?;
        let plain = decrypt_all_bytes(&ct, pass).ok()?;
        return serde_json::from_slice(&plain).ok();
    }
    if let Some(json_body) = trimmed.strip_prefix(OPLOG_PREFIX) {
        return serde_json::from_str(json_body.trim()).ok();
    }
    None
}

/// Return `true` when `text` looks like any Gravbay oplog message (even if undecryptable).
pub(super) fn is_oplog_message(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with(OPLOG_PREFIX) || trimmed.starts_with(OPLOG_ENC_PREFIX)
}

/// Apply one oplog mutation idempotently to the in-memory `DriveIndex`.
pub(super) fn apply_oplog_to_index(index: &mut DriveIndex, op: &OplogOp) {
    match op {
        OplogOp::Mkdir { path } => {
            if let Ok(rp) = RemotePath::parse(path) {
                index.mkdir(&rp);
            }
        }
        OplogOp::Put {
            path,
            size,
            modified_unix,
            parts,
            sender_id,
            ..
        } => {
            if let Ok(rp) = RemotePath::parse(path) {
                let meta = DriveFileMeta {
                    size: *size,
                    modified_unix: *modified_unix,
                    parts: parts.clone(),
                    unmanaged: false,
                    sender_id: *sender_id,
                };
                let _ = index.upsert_file(&rp, meta);
            }
        }
        OplogOp::Rename { from, to } => {
            if let (Ok(rp_from), Ok(rp_to)) = (RemotePath::parse(from), RemotePath::parse(to)) {
                let _ = index.rename(&rp_from, &rp_to);
            }
        }
        OplogOp::Remove { path, recursive } => {
            if let Ok(rp) = RemotePath::parse(path) {
                let _ = index.remove(&rp, *recursive);
            }
        }
    }
}

/// Apply one oplog mutation directly to the local SQLite database without full table rewrites.
pub(super) fn apply_oplog_to_sql(db_path: &Path, op: &OplogOp) -> CoreResult<()> {
    match op {
        OplogOp::Mkdir { path } => apply_mkdir_sql(db_path, path),
        OplogOp::Put {
            path,
            size,
            modified_unix,
            parts,
            sender_id,
            ..
        } => apply_upsert_file_sql(
            db_path,
            path,
            &DriveFileMeta {
                size: *size,
                modified_unix: *modified_unix,
                parts: parts.clone(),
                unmanaged: false,
                sender_id: *sender_id,
            },
        ),
        OplogOp::Rename { from, to } => apply_rename_sql(db_path, from, to),
        OplogOp::Remove { path, recursive } => apply_remove_sql(db_path, path, *recursive),
    }
}

/// Send one oplog mutation message to Telegram; returns `Ok(None)` if payload needs a snapshot.
pub(super) async fn send_oplog_op(
    client: &Client,
    peer: PeerRef,
    op: &OplogOp,
    passphrase: Option<&SecretString>,
) -> CoreResult<Option<i32>> {
    let Some(text) = format_oplog_message(op, passphrase)? else {
        return Ok(None);
    };
    let msg = with_flood_wait(|| client.send_message(peer, InputMessage::new().text(text.clone())))
        .await?;
    Ok(Some(msg.id()))
}

/// Export the local SQLite database as `.db.gz` (or `.db.gz.enc`), upload it, and pin/edit it.
#[allow(clippy::too_many_arguments)]
pub(super) async fn compact_snapshot_to_telegram(
    client: Client,
    peer: PeerRef,
    msg_id_slot: Arc<Mutex<Option<i32>>>,
    db_path: &Path,
    target_key: &str,
    role_label: &str,
    last_synced_msg_id: i32,
    passphrase: Option<&SecretString>,
) -> CoreResult<Option<i32>> {
    let db_c = db_path.to_path_buf();
    let pass_c = passphrase.cloned();
    let payload =
        tokio::task::spawn_blocking(move || export_snapshot_db_gz(&db_c, pass_c.as_ref()))
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("snapshot export task failed: {e}"),
            })??;
    let filename = snapshot_filename(passphrase.is_some()).to_string();
    let mut cursor = std::io::Cursor::new(payload.clone());
    let uploaded = client
        .upload_stream(&mut cursor, payload.len(), filename)
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("failed to upload Telegram Drive snapshot: {e}"),
        })?;

    let existing = *msg_id_slot.lock().await;
    let snapshot_id = if let Some(id) = existing {
        let edit = with_flood_wait(|| {
            let input = InputMessage::new()
                .text("Gravbay Drive index (do not delete)")
                .document(uploaded.clone());
            client.edit_message(peer, id, input)
        })
        .await;
        if edit.is_ok() {
            id
        } else {
            let sent = with_flood_wait(|| {
                let input = InputMessage::new()
                    .text("Gravbay Drive index (do not delete)")
                    .document(uploaded.clone());
                client.send_message(peer, input)
            })
            .await?;
            let _ = sent.pin().await;
            sent.id()
        }
    } else {
        let sent = with_flood_wait(|| {
            let input = InputMessage::new()
                .text("Gravbay Drive index (do not delete)")
                .document(uploaded.clone());
            client.send_message(peer, input)
        })
        .await?;
        let _ = sent.pin().await;
        sent.id()
    };

    *msg_id_slot.lock().await = Some(snapshot_id);
    let db_save = db_path.to_path_buf();
    let key_save = target_key.to_string();
    let role_save = role_label.to_string();
    let new_cursor = last_synced_msg_id.max(snapshot_id);
    let _ = tokio::task::spawn_blocking(move || {
        let _ = update_cursors_sql(&db_save, &key_save, &role_save, Some(snapshot_id), 0, new_cursor);
    })
    .await;
    Ok(Some(snapshot_id))
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use gravbay_core::SecretString;

    use super::{
        apply_oplog_to_index, format_oplog_message, is_oplog_message, parse_oplog_message,
        OplogOp,
    };
    use crate::telegram::index::{DriveIndex, DrivePart};

    #[test]
    fn oplog_roundtrip_plain_and_encrypted() {
        let op = OplogOp::Put {
            path: "/Docs/spec.pdf".to_string(),
            size: 2048,
            modified_unix: Some(1_700_000_000),
            parts: vec![DrivePart {
                index: 0,
                message_id: 55,
                size: 2048,
            }],
            sender_id: Some(9),
            topic_id: Some(3),
        };
        let plain = format_oplog_message(&op, None).expect("fmt").expect("fits");
        assert!(is_oplog_message(&plain));
        assert_eq!(parse_oplog_message(&plain, None), Some(op.clone()));

        let pass = SecretString::new("my-passphrase".to_string());
        let enc = format_oplog_message(&op, Some(&pass))
            .expect("fmt enc")
            .expect("fits");
        assert!(is_oplog_message(&enc));
        assert!(parse_oplog_message(&enc, None).is_none());
        assert_eq!(parse_oplog_message(&enc, Some(&pass)), Some(op));
    }

    #[test]
    fn oplog_replay_is_idempotent_and_converges_by_order() {
        let mut idx = DriveIndex::default();
        let ops = vec![
            OplogOp::Mkdir {
                path: "/A".to_string(),
            },
            OplogOp::Put {
                path: "/A/note.txt".to_string(),
                size: 10,
                modified_unix: None,
                parts: vec![DrivePart {
                    index: 0,
                    message_id: 1,
                    size: 10,
                }],
                sender_id: None,
                topic_id: None,
            },
            OplogOp::Rename {
                from: "/A/note.txt".to_string(),
                to: "/A/final.txt".to_string(),
            },
            OplogOp::Mkdir {
                path: "/A".to_string(),
            },
        ];
        for op in &ops {
            apply_oplog_to_index(&mut idx, op);
        }
        assert!(idx.folders.contains("/A"));
        assert!(!idx.files.contains_key("/A/note.txt"));
        assert!(idx.files.contains_key("/A/final.txt"));

        // Replaying Mkdir & Put after Remove keeps final order deterministic.
        apply_oplog_to_index(
            &mut idx,
            &OplogOp::Remove {
                path: "/A/final.txt".to_string(),
                recursive: false,
            },
        );
        assert!(!idx.files.contains_key("/A/final.txt"));
    }
}
