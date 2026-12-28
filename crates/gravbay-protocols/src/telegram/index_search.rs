//! Instant cross-folder SQLite search for Telegram Drive (`N5`).

use std::path::Path;

use chrono::{TimeZone, Utc};
use gravbay_core::{CoreResult, EntryKind, RemoteEntry, RemotePath};
use rusqlite::params;

use super::index_sql::open_index_db;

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

/// Query indexed Telegram Drive files across all virtual folders using SQLite `LIKE`.
pub(super) fn search_cached_files(
    db_path: &Path,
    query: &str,
    limit: usize,
) -> CoreResult<Vec<RemoteEntry>> {
    let q = query.trim();
    if q.is_empty() || !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = open_index_db(db_path)?;
    let pattern = format!("%{}%", escape_like(q));
    let lim = limit.clamp(1, 500) as i64;
    let Ok(mut stmt) = conn.prepare(
        "SELECT path, name, size, modified_unix FROM files
         WHERE name LIKE ?1 ESCAPE '\\' OR path LIKE ?1 ESCAPE '\\'
         ORDER BY name COLLATE NOCASE LIMIT ?2",
    ) else {
        return Ok(Vec::new());
    };
    let Ok(rows) = stmt.query_map(params![pattern, lim], |row| {
        let path: String = row.get(0)?;
        let name: String = row.get(1)?;
        let size: i64 = row.get(2)?;
        let modified_unix: Option<i64> = row.get(3)?;
        Ok((path, name, size, modified_unix))
    }) else {
        return Ok(Vec::new());
    };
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
