//! Bounded manual sync scanning member root folders into `/Inbox/<member_name>/...`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use gravbay_core::{CoreError, CoreResult, RemotePath};

use super::index::{PoolFileRecord, PoolIndex};
use super::ConnectedPoolMember;

const MAX_SYNC_DEPTH: usize = 4;
const MAX_SYNC_ENTRIES: usize = 1000;

fn sanitize_segment(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .collect();
    if cleaned.is_empty() {
        "member".to_string()
    } else {
        cleaned
    }
}

/// Scan `member.config.root_prefix` and insert unindexed files under `/Inbox/<label>/...`.
pub(super) async fn sync_member(
    index: &Arc<Mutex<PoolIndex>>,
    member: &ConnectedPoolMember,
) -> CoreResult<usize> {
    let root = RemotePath::parse(if member.config.root_prefix.trim().is_empty() {
        "/gravbay-pool"
    } else {
        member.config.root_prefix.trim()
    })?;
    let inbox_base = format!("/Inbox/{}", sanitize_segment(&member.label));
    let mut queue = VecDeque::from([(root.clone(), 0_usize)]);
    let mut scanned = 0_usize;
    let mut added = 0_usize;

    while let Some((dir, depth)) = queue.pop_front() {
        if scanned >= MAX_SYNC_ENTRIES {
            break;
        }
        let Ok(entries) = member.fs.list(&dir).await else {
            continue;
        };
        for entry in entries {
            if scanned >= MAX_SYNC_ENTRIES {
                break;
            }
            scanned += 1;
            if entry.is_dir() {
                if depth + 1 < MAX_SYNC_DEPTH {
                    queue.push_back((entry.path, depth + 1));
                }
                continue;
            }
            let rpath_str = entry.path.as_str().to_string();
            let already_known = index
                .lock()
                .map_err(|_| CoreError::Connection {
                    message: "pool index lock poisoned".to_string(),
                })?
                .has_remote_path(&member.config.bookmark_id, &rpath_str)?;
            if already_known {
                continue;
            }
            let rel = rpath_str
                .strip_prefix(root.as_str())
                .unwrap_or(&rpath_str)
                .trim_start_matches('/');
            let vpath = format!("{inbox_base}/{rel}");
            let rec = PoolFileRecord {
                path: vpath,
                size: entry.size.unwrap_or(0),
                modified_unix: entry.modified.map(|dt| dt.timestamp()),
                member_id: member.config.bookmark_id.clone(),
                remote_path: rpath_str,
                encrypted: false,
            };
            index
                .lock()
                .map_err(|_| CoreError::Connection {
                    message: "pool index lock poisoned".to_string(),
                })?
                .upsert_file(&rec)?;
            added += 1;
        }
    }
    Ok(added)
}
