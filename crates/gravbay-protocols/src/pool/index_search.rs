//! Instant cross-folder SQLite search for Storage Pools (`N5`).

use chrono::{TimeZone, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};
use rusqlite::params;

use super::index::PoolIndex;

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for ch in input.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

impl PoolIndex {
    /// Search indexed files across all virtual directories using an escaped `LIKE` query.
    pub fn search_files(&self, query: &str, limit: usize) -> CoreResult<Vec<RemoteEntry>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", escape_like(q));
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT path, name, size, modified_unix FROM files
                 WHERE name LIKE ?1 ESCAPE '\\' OR path LIKE ?1 ESCAPE '\\'
                 ORDER BY name COLLATE NOCASE LIMIT ?2",
            )
            .map_err(|e| CoreError::Connection {
                message: format!("pool search prepare failed: {e}"),
            })?;
        let rows = stmt
            .query_map(params![pattern, lim], |row| {
                let path: String = row.get(0)?;
                let name: String = row.get(1)?;
                let size: i64 = row.get(2)?;
                let modified_unix: Option<i64> = row.get(3)?;
                Ok((path, name, size, modified_unix))
            })
            .map_err(|e| CoreError::Connection {
                message: format!("pool search query failed: {e}"),
            })?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            let (path_str, name, size, modified_unix) = row;
            if let Ok(path) = RemotePath::parse(&path_str) {
                let modified = modified_unix.and_then(|ts| Utc.timestamp_opt(ts, 0).single());
                out.push(RemoteEntry {
                    name,
                    path,
                    kind: EntryKind::File,
                    size: Some(size.max(0) as u64),
                    modified,
                    permissions: None,
                    owner: None,
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::index::PoolFileRecord;
    use super::*;

    #[test]
    fn searches_across_virtual_folders_with_like_escape() {
        let idx = PoolIndex::open_in_memory().expect("mem db");
        idx.upsert_file(&PoolFileRecord {
            path: "/Docs/report_100%.pdf".to_string(),
            size: 1200,
            modified_unix: Some(1_700_000_000),
            member_id: "m1".to_string(),
            remote_path: "/x".to_string(),
            encrypted: false,
        })
        .expect("insert");
        let hits = idx.search_files("100%", 20).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "report_100%.pdf");
        assert!(idx.search_files("missing", 20).expect("miss").is_empty());
    }
}
