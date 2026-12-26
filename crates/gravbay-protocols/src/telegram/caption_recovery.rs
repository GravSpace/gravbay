//! Fallback index recovery from `gravbay:v1` captions, oplog replay, and direct uploads.

use grammers_client::Client;
use grammers_session::types::PeerRef;
use gravbay_core::{CoreResult, SecretString};

use super::auth::map_inv_err;
use super::caption::parse_caption;
use super::index::DriveIndex;
use super::oplog::{apply_oplog_to_index, parse_oplog_message};
use super::sync::extract_media_info;
use super::topics::{extract_topic_id, TopicMap};

/// Rebuild a `DriveIndex` from full Telegram message history (used when snapshot is missing/corrupt).
pub(super) async fn rebuild_index_from_history(
    client: &Client,
    peer: PeerRef,
    passphrase: Option<&SecretString>,
    topics: &TopicMap,
) -> CoreResult<DriveIndex> {
    let mut index = DriveIndex::default();
    let mut iter = client.iter_messages(peer).reverse(true);
    while let Some(msg) = iter.next().await.map_err(map_inv_err)? {
        let msg_id = msg.id();
        if msg_id > index.last_synced_msg_id {
            index.last_synced_msg_id = msg_id;
        }
        let sender_id = msg.sender_id().and_then(|id| id.bare_id());
        let modified_unix = Some(msg.date().as_second());
        let topic_dir = extract_topic_id(&msg).and_then(|id| topics.folder_for_id(id));
        let media = extract_media_info(&msg);
        apply_history_message(
            &mut index,
            msg_id,
            msg.text(),
            passphrase,
            media,
            topic_dir.as_deref(),
            modified_unix,
            sender_id,
        );
    }
    Ok(index)
}

/// Pure single-message projection used by both live recovery and unit tests.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_history_message(
    index: &mut DriveIndex,
    msg_id: i32,
    text: &str,
    passphrase: Option<&SecretString>,
    media: Option<(String, u64, Option<i64>)>,
    topic_dir: Option<&str>,
    modified_unix: Option<i64>,
    sender_id: Option<i64>,
) {
    if let Some(op) = parse_oplog_message(text, passphrase) {
        apply_oplog_to_index(index, &op);
        return;
    }
    if let Some(meta) = parse_caption(text) {
        index.merge_caption_part(msg_id, &meta, modified_unix, sender_id);
        return;
    }
    if index.has_message_id(msg_id) {
        return;
    }
    if let Some((name, size, ts)) = media {
        if let Some(folder) = topic_dir {
            index.upsert_unmanaged_in_dir(folder, msg_id, &name, size, ts, sender_id);
        } else {
            index.upsert_unmanaged_file(msg_id, &name, size, ts, sender_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::apply_history_message;
    use crate::telegram::index::DriveIndex;

    #[test]
    fn rebuild_combines_multipart_captions_oplog_and_topic_media() {
        let mut idx = DriveIndex::default();
        apply_history_message(
            &mut idx,
            1,
            "/Arc/big.bin\nSize: 200 B (200 B)\nPart: 1/2 (100 B)\ngravbay:v1",
            None,
            None,
            None,
            Some(10),
            Some(1),
        );
        apply_history_message(
            &mut idx,
            2,
            "/Arc/big.bin\nSize: 200 B (200 B)\nPart: 2/2 (100 B)\ngravbay:v1",
            None,
            None,
            None,
            Some(11),
            Some(1),
        );
        apply_history_message(
            &mut idx,
            3,
            r#"gravbay:op:v1 {"op":"mkdir","path":"/Empty"}"#,
            None,
            None,
            None,
            Some(12),
            Some(1),
        );
        apply_history_message(
            &mut idx,
            4,
            "",
            None,
            Some(("inv.pdf".to_string(), 42, Some(13))),
            Some("/Invoices"),
            Some(13),
            Some(2),
        );
        assert!(idx.folders.contains("/Empty"));
        assert_eq!(idx.files.get("/Arc/big.bin").map(|f| f.parts.len()), Some(2));
        assert!(idx.files.contains_key("/Invoices/inv.pdf"));
    }
}
