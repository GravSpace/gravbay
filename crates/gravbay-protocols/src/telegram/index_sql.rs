//! Incremental SQLite cache operations (`schema_version = "2"`) for Telegram Drive.
//!
//! Stores folders, files, oplog cursors, and Forum topic mappings locally so
//! daily mutations update only affected rows instead of rewriting every table.

use std::path::Path;

use gravbay_core::{CoreError, CoreResult};
use rusqlite::{params, Connection, Transaction};

use super::index::{DriveFileMeta, DriveIndex, DrivePart};

pub(super) const DB_SCHEMA_VERSION_V2: &str = "2";

/// Local cache metadata + reconstructed `DriveIndex`.
pub(super) struct CachedState {
    pub(super) index: DriveIndex,
    pub(super) base_snapshot_msg_id: Option<i32>,
    pub(super) oplog_since_snapshot: usize,
    pub(super) topics: Vec<(i32, String)>,
}

fn db_err(ctx: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::Config { message: format!("{ctx}: {e}") }
}

/// Open/initialize the local SQLite database with v2 schema (`0600` on Unix).
pub(super) fn open_index_db(path: &Path) -> CoreResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| db_err("create Telegram cache dir", e))?;
    }
    let conn = Connection::open(path).map_err(|e| db_err("open Telegram index db", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA cache_size=-2000;
         PRAGMA wal_autocheckpoint=500;
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS dirs (path TEXT PRIMARY KEY, parent TEXT NOT NULL, name TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS idx_dirs_parent ON dirs(parent, name);
         CREATE TABLE IF NOT EXISTS files (
             path TEXT PRIMARY KEY, parent TEXT NOT NULL, name TEXT NOT NULL,
             size INTEGER NOT NULL, modified_unix INTEGER, parts_json TEXT NOT NULL,
             unmanaged INTEGER NOT NULL DEFAULT 0, sender_id INTEGER
         );
         CREATE INDEX IF NOT EXISTS idx_files_parent ON files(parent, name);
         CREATE TABLE IF NOT EXISTS topics (topic_id INTEGER PRIMARY KEY, title TEXT NOT NULL);",
    )
    .map_err(|e| db_err("init Telegram index schema v2", e))?;
    Ok(conn)
}

pub(super) fn split_parent_name(path: &str) -> (&str, &str) {
    if path == "/" {
        return ("", "/");
    }
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some((parent, name)) => (parent, name),
        None => ("/", path),
    }
}

pub(super) fn get_meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .ok()
}

pub(super) fn set_meta(tx: &Transaction<'_>, key: &str, value: &str) -> CoreResult<()> {
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .map_err(|e| CoreError::Config {
        message: format!("failed to write Telegram cache meta: {e}"),
    })?;
    Ok(())
}

/// Load a cached index from SQLite (accepting v1 legacy caches transparently).
pub(super) fn load_cached_state(path: &Path, target_key: &str) -> Option<CachedState> {
    if !path.exists() {
        return None;
    }
    let conn = open_index_db(path).ok()?;
    let saved_ver = get_meta(&conn, "schema_version")?;
    let saved_target = get_meta(&conn, "target_key")?;
    if (saved_ver != DB_SCHEMA_VERSION_V2 && saved_ver != "1") || saved_target != target_key {
        return None;
    }
    let last_synced_msg_id = get_meta(&conn, "last_synced_msg_id")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    let base_snapshot_msg_id = get_meta(&conn, "base_snapshot_msg_id")
        .or_else(|| get_meta(&conn, "manifest_msg_id"))
        .and_then(|v| v.parse::<i32>().ok());
    let oplog_since_snapshot = get_meta(&conn, "oplog_since_snapshot")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);

    let index = read_index_from_conn(&conn, last_synced_msg_id);
    let topics = read_topics(&conn);
    Some(CachedState {
        index,
        base_snapshot_msg_id,
        oplog_since_snapshot,
        topics,
    })
}

/// Read `DriveIndex` rows from an already-open SQLite connection.
pub(super) fn read_index_from_conn(conn: &Connection, last_synced_msg_id: i32) -> DriveIndex {
    let mut idx = DriveIndex::default();
    idx.last_synced_msg_id = last_synced_msg_id;
    if let Ok(mut stmt) = conn.prepare("SELECT path FROM dirs") {
        if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
            for p in rows.flatten() {
                idx.folders.insert(p);
            }
        }
    }
    if let Ok(mut stmt) = conn.prepare(
        "SELECT path, size, modified_unix, parts_json, unmanaged, sender_id FROM files",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<i64>>(5)?,
            ))
        }) {
            for (fpath, size, modified_unix, parts_json, unmanaged, sender_id) in rows.flatten() {
                let Ok(parts) = serde_json::from_str::<Vec<DrivePart>>(&parts_json) else {
                    continue;
                };
                idx.files.insert(
                    fpath,
                    DriveFileMeta {
                        size: u64::try_from(size).unwrap_or(0),
                        modified_unix,
                        parts,
                        unmanaged: unmanaged != 0,
                        sender_id,
                    },
                );
            }
        }
    }
    idx.folders.insert("/".to_string());
    idx.rebuild_runtime_indexes();
    idx
}

pub(super) fn read_topics(conn: &Connection) -> Vec<(i32, String)> {
    let Ok(mut stmt) = conn.prepare("SELECT topic_id, title FROM topics ORDER BY topic_id") else {
        return Vec::new();
    };
    stmt.query_map([], |row| Ok((row.get::<_, i32>(0)?, row.get::<_, String>(1)?)))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

/// Replace all topic mappings atomically in SQLite.
pub(super) fn save_topics(path: &Path, topics: &[(i32, String)]) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| db_err("begin topics tx", e))?;
    tx.execute("DELETE FROM topics", []).map_err(|e| db_err("clear topics", e))?;
    {
        let mut stmt = tx
            .prepare("INSERT OR REPLACE INTO topics (topic_id, title) VALUES (?1, ?2)")
            .map_err(|e| db_err("prepare topic insert", e))?;
        for (id, title) in topics {
            stmt.execute(params![id, title]).map_err(|e| db_err("insert topic", e))?;
        }
    }
    tx.commit().map_err(|e| db_err("commit topics tx", e))
}

/// Write a complete `DriveIndex` snapshot + v2 metadata (used after snapshot import/recovery).
pub(super) fn save_full_state(
    path: &Path,
    target_key: &str,
    role_label: &str,
    base_snapshot_msg_id: Option<i32>,
    oplog_since_snapshot: usize,
    index: &DriveIndex,
) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| db_err("begin Telegram cache tx", e))?;
    tx.execute("DELETE FROM dirs", []).map_err(|e| db_err("clear cached dirs", e))?;
    tx.execute("DELETE FROM files", []).map_err(|e| db_err("clear cached files", e))?;
    for dir in &index.folders {
        insert_dir_row(&tx, dir)?;
    }
    for (fpath, meta) in &index.files {
        upsert_file_row(&tx, fpath, meta)?;
    }
    write_state_meta(&tx, target_key, role_label, base_snapshot_msg_id, oplog_since_snapshot, index.last_synced_msg_id)?;
    tx.commit().map_err(|e| db_err("commit Telegram cache tx", e))
}

pub(super) fn write_state_meta(
    tx: &Transaction<'_>,
    target_key: &str,
    role_label: &str,
    base_snapshot_msg_id: Option<i32>,
    oplog_since_snapshot: usize,
    last_synced_msg_id: i32,
) -> CoreResult<()> {
    set_meta(tx, "schema_version", DB_SCHEMA_VERSION_V2)?;
    set_meta(tx, "target_key", target_key)?;
    set_meta(tx, "role", role_label)?;
    set_meta(tx, "last_synced_msg_id", &last_synced_msg_id.to_string())?;
    set_meta(
        tx,
        "oplog_since_snapshot",
        &oplog_since_snapshot.to_string(),
    )?;
    if let Some(id) = base_snapshot_msg_id {
        let s = id.to_string();
        set_meta(tx, "base_snapshot_msg_id", &s)?;
        set_meta(tx, "manifest_msg_id", &s)?;
    } else {
        let _ = tx.execute("DELETE FROM meta WHERE key = 'base_snapshot_msg_id'", []);
        let _ = tx.execute("DELETE FROM meta WHERE key = 'manifest_msg_id'", []);
    }
    Ok(())
}

pub(super) fn insert_dir_row(tx: &Transaction<'_>, path: &str) -> CoreResult<()> {
    let (parent, name) = split_parent_name(path);
    tx.execute(
        "INSERT OR REPLACE INTO dirs (path, parent, name) VALUES (?1, ?2, ?3)",
        params![path, parent, name],
    )
    .map_err(|e| CoreError::Config {
        message: format!("failed to insert cached dir: {e}"),
    })?;
    Ok(())
}

pub(super) fn upsert_file_row(
    tx: &Transaction<'_>,
    path: &str,
    meta: &DriveFileMeta,
) -> CoreResult<()> {
    let (parent, name) = split_parent_name(path);
    let parts_json = serde_json::to_string(&meta.parts).unwrap_or_else(|_| "[]".to_string());
    let size_i64 = i64::try_from(meta.size).unwrap_or(i64::MAX);
    tx.execute(
        "INSERT OR REPLACE INTO files \
         (path, parent, name, size, modified_unix, parts_json, unmanaged, sender_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            path,
            parent,
            name,
            size_i64,
            meta.modified_unix,
            parts_json,
            i64::from(meta.unmanaged),
            meta.sender_id,
        ],
    )
    .map_err(|e| CoreError::Config {
        message: format!("failed to upsert cached file: {e}"),
    })?;
    Ok(())
}

/// Apply one incremental directory insert (+ ancestors) in SQLite.
pub(super) fn apply_mkdir_sql(path: &Path, dir_path: &str) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| CoreError::Config {
        message: format!("failed to begin mkdir tx: {e}"),
    })?;
    insert_parents_sql(&tx, dir_path)?;
    insert_dir_row(&tx, dir_path)?;
    tx.commit().map_err(|e| CoreError::Config {
        message: format!("failed to commit mkdir tx: {e}"),
    })?;
    Ok(())
}

/// Apply one incremental file upsert (+ ancestors) in SQLite.
pub(super) fn apply_upsert_file_sql(
    path: &Path,
    file_path: &str,
    meta: &DriveFileMeta,
) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| CoreError::Config {
        message: format!("failed to begin upsert tx: {e}"),
    })?;
    insert_parents_sql(&tx, file_path)?;
    upsert_file_row(&tx, file_path, meta)?;
    tx.commit().map_err(|e| CoreError::Config {
        message: format!("failed to commit upsert tx: {e}"),
    })?;
    Ok(())
}

/// Apply one incremental rename (file or directory subtree) in SQLite.
pub(super) fn apply_rename_sql(path: &Path, from: &str, to: &str) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| CoreError::Config {
        message: format!("failed to begin rename tx: {e}"),
    })?;
    insert_parents_sql(&tx, to)?;
    type FileRow = (i64, Option<i64>, String, i64, Option<i64>);
    type NamedFileRow = (String, i64, Option<i64>, String, i64, Option<i64>);
    let moved_file: Option<FileRow> = tx
        .query_row(
            "SELECT size, modified_unix, parts_json, unmanaged, sender_id FROM files WHERE path = ?1",
            [from],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok();
    if let Some((size, modified_unix, parts_json, unmanaged, sender_id)) = moved_file {
        let _ = tx.execute("DELETE FROM files WHERE path = ?1", [from]);
        let (parent, name) = split_parent_name(to);
        tx.execute(
            "INSERT OR REPLACE INTO files \
             (path, parent, name, size, modified_unix, parts_json, unmanaged, sender_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![to, parent, name, size, modified_unix, parts_json, unmanaged, sender_id],
        )
        .map_err(|e| CoreError::Config {
            message: format!("failed to move file row: {e}"),
        })?;
    } else {
        let prefix = format!("{from}/");
        let like_pat = format!("{}%", escape_like(&prefix));
        let dirs: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT path FROM dirs WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'")
                .map_err(|e| CoreError::Config {
                    message: format!("failed to query rename dirs: {e}"),
                })?;
            let rows = stmt
                .query_map(params![from, like_pat], |r| r.get::<_, String>(0))
                .map_err(|e| CoreError::Config {
                    message: format!("failed to read rename dirs: {e}"),
                })?;
            rows.flatten().collect()
        };
        let files: Vec<NamedFileRow> = {
            let mut stmt = tx
                .prepare(
                    "SELECT path, size, modified_unix, parts_json, unmanaged, sender_id \
                     FROM files WHERE path LIKE ?1 ESCAPE '\\'",
                )
                .map_err(|e| CoreError::Config {
                    message: format!("failed to query rename files: {e}"),
                })?;
            let rows = stmt
                .query_map([like_pat.clone()], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })
                .map_err(|e| CoreError::Config {
                    message: format!("failed to read rename files: {e}"),
                })?;
            rows.flatten().collect()
        };
        let _ = tx.execute(
            "DELETE FROM dirs WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'",
            params![from, like_pat],
        );
        let _ = tx.execute("DELETE FROM files WHERE path LIKE ?1 ESCAPE '\\'", [like_pat]);
        for d in dirs {
            let suffix = d.strip_prefix(from).unwrap_or("");
            insert_dir_row(&tx, &format!("{to}{suffix}"))?;
        }
        for (old_p, size, modified_unix, parts_json, unmanaged, sender_id) in files {
            let suffix = old_p.strip_prefix(from).unwrap_or("");
            let new_p = format!("{to}{suffix}");
            let (parent, name) = split_parent_name(&new_p);
            tx.execute(
                "INSERT OR REPLACE INTO files \
                 (path, parent, name, size, modified_unix, parts_json, unmanaged, sender_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![new_p, parent, name, size, modified_unix, parts_json, unmanaged, sender_id],
            )
            .map_err(|e| CoreError::Config {
                message: format!("failed to move nested file row: {e}"),
            })?;
        }
    }
    tx.commit().map_err(|e| CoreError::Config {
        message: format!("failed to commit rename tx: {e}"),
    })?;
    Ok(())
}

/// Apply one incremental delete (file or directory subtree) in SQLite.
pub(super) fn apply_remove_sql(path: &Path, target: &str, recursive: bool) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| CoreError::Config {
        message: format!("failed to begin remove tx: {e}"),
    })?;
    let _ = tx.execute("DELETE FROM files WHERE path = ?1", [target]);
    let _ = tx.execute("DELETE FROM dirs WHERE path = ?1", [target]);
    if recursive {
        let like_pat = format!("{}%", escape_like(&format!("{target}/")));
        let _ = tx.execute("DELETE FROM files WHERE path LIKE ?1 ESCAPE '\\'", [&like_pat]);
        let _ = tx.execute("DELETE FROM dirs WHERE path LIKE ?1 ESCAPE '\\'", [&like_pat]);
    }
    tx.commit().map_err(|e| CoreError::Config {
        message: format!("failed to commit remove tx: {e}"),
    })?;
    Ok(())
}

/// Update sync cursor and oplog counter without touching `dirs` or `files` rows.
pub(super) fn update_cursors_sql(
    path: &Path,
    target_key: &str,
    role_label: &str,
    base_snapshot_msg_id: Option<i32>,
    oplog_since_snapshot: usize,
    last_synced_msg_id: i32,
) -> CoreResult<()> {
    let mut conn = open_index_db(path)?;
    let tx = conn.transaction().map_err(|e| CoreError::Config {
        message: format!("failed to begin cursor tx: {e}"),
    })?;
    write_state_meta(
        &tx,
        target_key,
        role_label,
        base_snapshot_msg_id,
        oplog_since_snapshot,
        last_synced_msg_id,
    )?;
    tx.commit().map_err(|e| CoreError::Config {
        message: format!("failed to commit cursor tx: {e}"),
    })?;
    Ok(())
}

fn insert_parents_sql(tx: &Transaction<'_>, path: &str) -> CoreResult<()> {
    insert_dir_row(tx, "/")?;
    let mut cur = path;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if parent.is_empty() {
            break;
        }
        insert_dir_row(tx, parent)?;
        cur = parent;
    }
    Ok(())
}

fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
