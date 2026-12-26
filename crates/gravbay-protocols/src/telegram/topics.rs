//! Telegram Forum Topics mapping for Supergroups (`forum: true`).
//!
//! Maps top-level virtual folders (`/Invoices`, `/Media`, ...) 1:1 to native
//! Telegram Forum Topics so files stay organized both in Gravbay and in Telegram.

use std::collections::HashMap;

use grammers_client::message::Message;
use grammers_client::Client;
use grammers_session::types::PeerRef;
use grammers_tl_types as tl;
use gravbay_core::{CoreError, CoreResult};

use super::transfer::with_flood_wait;

const GENERAL_TOPIC_ID: i32 = 1;
const TOPIC_PAGE_LIMIT: i32 = 100;
const MAX_TOPIC_TITLE_CHARS: usize = 128;

/// Bi-directional mapping between Telegram Forum `topic_id` and top-level folder path (`/Name`).
#[derive(Debug, Default, Clone)]
pub(super) struct TopicMap {
    by_id: HashMap<i32, String>,
    by_title: HashMap<String, i32>,
}

impl TopicMap {
    pub(super) fn from_pairs(pairs: Vec<(i32, String)>) -> Self {
        let mut map = Self::default();
        for (id, title) in pairs {
            map.insert(id, title);
        }
        map
    }

    pub(super) fn insert(&mut self, topic_id: i32, title: String) {
        let clean = sanitize_topic_title(&title);
        if clean.is_empty() || topic_id == GENERAL_TOPIC_ID {
            return;
        }
        self.by_title.insert(clean.to_lowercase(), topic_id);
        self.by_id.insert(topic_id, clean);
    }

    pub(super) fn id_for_title(&self, title: &str) -> Option<i32> {
        let key = sanitize_topic_title(title).to_lowercase();
        self.by_title.get(&key).copied()
    }

    #[cfg(test)]
    pub(super) fn id_for_path(&self, path: &str) -> Option<i32> {
        first_path_segment(path).and_then(|seg| self.id_for_title(seg))
    }

    /// Return `"/<TopicTitle>"` for a known Forum topic ID (excludes General topic `1`).
    pub(super) fn folder_for_id(&self, topic_id: i32) -> Option<String> {
        if topic_id == GENERAL_TOPIC_ID {
            return None;
        }
        self.by_id.get(&topic_id).map(|t| format!("/{t}"))
    }

    pub(super) fn rename_title(&mut self, old_title: &str, new_title: &str) -> Option<i32> {
        let old_key = sanitize_topic_title(old_title).to_lowercase();
        let id = self.by_title.remove(&old_key)?;
        self.insert(id, new_title.to_string());
        Some(id)
    }

    pub(super) fn remove_by_title(&mut self, title: &str) -> Option<i32> {
        let key = sanitize_topic_title(title).to_lowercase();
        let id = self.by_title.remove(&key)?;
        self.by_id.remove(&id);
        Some(id)
    }

    pub(super) fn to_pairs(&self) -> Vec<(i32, String)> {
        let mut out: Vec<(i32, String)> = self
            .by_id
            .iter()
            .map(|(id, title)| (*id, title.clone()))
            .collect();
        out.sort_by_key(|(id, _)| *id);
        out
    }
}

/// Extract the top-level folder segment (`/Invoices/2026/a.pdf` -> `Some("Invoices")`).
pub(super) fn first_path_segment(path: &str) -> Option<&str> {
    let trimmed = path.trim_start_matches('/');
    let (head, _) = trimmed.split_once('/')?;
    if head.is_empty() || head.eq_ignore_ascii_case("Inbox") {
        None
    } else {
        Some(head)
    }
}

/// Extract a folder name when `path` itself is a single top-level directory (`/Invoices`).
pub(super) fn top_level_dir_name(path: &str) -> Option<&str> {
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.eq_ignore_ascii_case("Inbox") {
        return None;
    }
    Some(trimmed)
}

/// Sanitize a folder segment into a valid Telegram Forum topic title.
pub(super) fn sanitize_topic_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | '\0' | '\r' | '\n') { '_' } else { c })
        .collect();
    cleaned
        .trim()
        .chars()
        .take(MAX_TOPIC_TITLE_CHARS)
        .collect()
}

/// Read the Forum topic root message ID from a received Telegram message header.
pub(super) fn extract_topic_id(msg: &Message) -> Option<i32> {
    let header = msg.reply_header()?;
    let tl::enums::MessageReplyHeader::Header(h) = header else {
        return None;
    };
    if !h.forum_topic {
        return None;
    }
    h.reply_to_top_id.or(h.reply_to_msg_id)
}

fn input_peer(peer: PeerRef) -> CoreResult<tl::enums::InputPeer> {
    let channel_id = peer.id.bare_id().ok_or(CoreError::Unsupported {
        operation: "forum topics",
        protocol: "Telegram",
    })?;
    Ok(tl::enums::InputPeer::Channel(tl::types::InputPeerChannel {
        channel_id,
        access_hash: peer.auth.hash(),
    }))
}

/// Fetch all Forum topics from a Supergroup via `messages.getForumTopics`.
pub(super) async fn load_topics_from_telegram(
    client: &Client,
    peer: PeerRef,
) -> CoreResult<Vec<(i32, String)>> {
    let ip = input_peer(peer)?;
    let mut topics = Vec::new();
    let mut offset_date = 0;
    let mut offset_id = 0;
    let mut offset_topic = 0;
    loop {
        let req = tl::functions::messages::GetForumTopics {
            peer: ip.clone(),
            q: None,
            offset_date,
            offset_id,
            offset_topic,
            limit: TOPIC_PAGE_LIMIT,
        };
        let resp = with_flood_wait(|| client.invoke(&req)).await?;
        let tl::enums::messages::ForumTopics::Topics(page) = resp;
        if page.topics.is_empty() {
            break;
        }
        let mut last_date = offset_date;
        let mut last_topic = offset_topic;
        let mut last_id = offset_id;
        let mut count_in_page = 0_i32;
        for t in page.topics {
            count_in_page += 1;
            if let tl::enums::ForumTopic::Topic(info) = t {
                last_date = info.date;
                last_topic = info.id;
                last_id = info.top_message;
                if info.id != GENERAL_TOPIC_ID {
                    topics.push((info.id, info.title));
                }
            }
        }
        if count_in_page < TOPIC_PAGE_LIMIT || last_topic == offset_topic {
            break;
        }
        offset_date = last_date;
        offset_topic = last_topic;
        offset_id = last_id;
    }
    Ok(topics)
}

/// Create a new Forum topic in a Supergroup and return its `topic_id` when present in updates.
pub(super) async fn create_topic_on_telegram(
    client: &Client,
    peer: PeerRef,
    raw_title: &str,
) -> CoreResult<Option<i32>> {
    let title = sanitize_topic_title(raw_title);
    if title.is_empty() {
        return Ok(None);
    }
    let mut rand_bytes = [0_u8; 8];
    getrandom::fill(&mut rand_bytes).map_err(|e| CoreError::Connection {
        message: format!("failed to generate topic random_id: {e}"),
    })?;
    let req = tl::functions::messages::CreateForumTopic {
        title_missing: false,
        peer: input_peer(peer)?,
        title,
        icon_color: None,
        icon_emoji_id: None,
        random_id: i64::from_le_bytes(rand_bytes),
        send_as: None,
    };
    let updates = with_flood_wait(|| client.invoke(&req)).await?;
    Ok(extract_created_topic_id(&updates))
}

fn extract_created_topic_id(updates: &tl::enums::Updates) -> Option<i32> {
    let list = match updates {
        tl::enums::Updates::Updates(u) => &u.updates,
        tl::enums::Updates::Combined(u) => &u.updates,
        _ => return None,
    };
    for u in list {
        match u {
            tl::enums::Update::NewChannelMessage(m) => {
                if let tl::enums::Message::Service(s) = &m.message {
                    return Some(s.id);
                }
            }
            tl::enums::Update::NewMessage(m) => {
                if let tl::enums::Message::Service(s) = &m.message {
                    return Some(s.id);
                }
            }
            _ => {}
        }
    }
    None
}

/// Rename an existing Forum topic title.
pub(super) async fn rename_topic_on_telegram(
    client: &Client,
    peer: PeerRef,
    topic_id: i32,
    new_title: &str,
) -> CoreResult<()> {
    let title = sanitize_topic_title(new_title);
    if title.is_empty() {
        return Ok(());
    }
    let req = tl::functions::messages::EditForumTopic {
        peer: input_peer(peer)?,
        topic_id,
        title: Some(title),
        icon_emoji_id: None,
        closed: None,
        hidden: None,
    };
    let _ = with_flood_wait(|| client.invoke(&req)).await?;
    Ok(())
}

/// Delete a Forum topic and its message history.
pub(super) async fn delete_topic_on_telegram(
    client: &Client,
    peer: PeerRef,
    topic_id: i32,
) -> CoreResult<()> {
    let req = tl::functions::messages::DeleteTopicHistory {
        peer: input_peer(peer)?,
        top_msg_id: topic_id,
    };
    let _ = with_flood_wait(|| client.invoke(&req)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{first_path_segment, sanitize_topic_title, top_level_dir_name, TopicMap};

    #[test]
    fn path_segment_and_topic_map_roundtrip() {
        assert_eq!(first_path_segment("/Invoices/2026/a.pdf"), Some("Invoices"));
        assert_eq!(first_path_segment("/Inbox/photo.jpg"), None);
        assert_eq!(first_path_segment("/root.txt"), None);
        assert_eq!(top_level_dir_name("/Invoices"), Some("Invoices"));
        assert_eq!(top_level_dir_name("/Invoices/2026"), None);
        assert_eq!(sanitize_topic_title("A/B\\C\n"), "A_B_C_");

        let mut map = TopicMap::from_pairs(vec![(1, "General".to_string()), (42, "Invoices".to_string())]);
        assert_eq!(map.folder_for_id(1), None);
        assert_eq!(map.folder_for_id(42), Some("/Invoices".to_string()));
        assert_eq!(map.id_for_path("/Invoices/sub/file.pdf"), Some(42));
        assert_eq!(map.rename_title("Invoices", "Receipts"), Some(42));
        assert_eq!(map.id_for_title("receipts"), Some(42));
        assert_eq!(map.remove_by_title("Receipts"), Some(42));
        assert_eq!(map.folder_for_id(42), None);
    }
}
