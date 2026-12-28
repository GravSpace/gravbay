//! Local SQLite metadata index for a Storage Pool (`dirs`, `files`, `meta`).

use std::collections::HashMap;
use std::path::Path;

use chrono::{TimeZone, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};
use rusqlite::{params, Connection, OptionalExtension};

/// Indexed metadata record pointing a virtual pool path to its physical backend object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolFileRecord {
    /// Virtual path inside the pool (e.g. `"/Docs/report.pdf"`).
    pub path: String,
    /// Original plaintext file size in bytes.
    pub size: u64,
    /// Last-modified Unix timestamp in seconds.
    pub modified_unix: Option<i64>,
    /// Bookmark ID of the pool member holding this file.
    pub member_id: String,
    /// Physical path on the member backend (e.g. `"/gravbay-pool/ab12cd34.gbe"`).
    pub remote_path: String,
    /// True if payload is wrapped in `GBE1` by the pool encryption layer.
    pub encrypted: bool,
}

/// Bundled SQLite index mapping virtual pool paths to backend member locations.
pub struct PoolIndex {
    conn: Connection,
}

fn db_err(op: &str, err: rusqlite::Error) -> CoreError {
    CoreError::Connection {
        message: format!("pool index {op} failed: {err}"),
    }
}

fn split_parent_name(path: &RemotePath) -> (String, String) {
    let p = path.as_str();
    if p == "/" {
        return (String::new(), "/".to_string());
    }
    let parent = path
        .parent()
        .map(|pp| pp.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());
    let name = path.file_name().to_string();
    (parent, name)
}

impl PoolIndex {
    pub(super) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Open or create an on-disk SQLite pool index at `path`.
    pub fn open(path: &Path) -> CoreResult<Self> {
        let conn = Connection::open(path).map_err(|e| db_err("open", e))?;
        let idx = Self { conn };
        idx.init_schema()?;
        Ok(idx)
    }

    /// Create an ephemeral in-memory index (used by unit tests).
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| db_err("open_in_memory", e))?;
        let idx = Self { conn };
        idx.init_schema()?;
        Ok(idx)
    }

    fn init_schema(&self) -> CoreResult<()> {
        self.conn
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA cache_size = -2000;
                 PRAGMA wal_autocheckpoint = 500;
                 CREATE TABLE IF NOT EXISTS meta (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS dirs (
                     path TEXT PRIMARY KEY,
                     parent TEXT NOT NULL,
                     name TEXT NOT NULL,
                     created_unix INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_dirs_parent ON dirs(parent, name);
                 CREATE TABLE IF NOT EXISTS files (
                     path TEXT PRIMARY KEY,
                     parent TEXT NOT NULL,
                     name TEXT NOT NULL,
                     size INTEGER NOT NULL,
                     modified_unix INTEGER,
                     member_id TEXT NOT NULL,
                     remote_path TEXT NOT NULL,
                     encrypted INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE INDEX IF NOT EXISTS idx_files_parent ON files(parent, name);
                 CREATE INDEX IF NOT EXISTS idx_files_member ON files(member_id, remote_path);",
            )
            .map_err(|e| db_err("init_schema", e))
    }

    /// Read round-robin cursor stored in `meta`.
    pub fn get_rr_cursor(&self) -> usize {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = 'rr_cursor'", [], |r| {
                r.get::<_, String>(0)
            })
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
    }

    /// Persist round-robin cursor into `meta`.
    pub fn set_rr_cursor(&self, cursor: usize) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES ('rr_cursor', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![cursor.to_string()],
            )
            .map_err(|e| db_err("set_rr_cursor", e))?;
        Ok(())
    }

    /// Ensure `path` and every ancestor directory exist in `dirs`.
    pub fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        let raw = path.as_str();
        if raw == "/" {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let mut built = String::new();
        for seg in raw.trim_start_matches('/').split('/').filter(|s| !s.is_empty()) {
            let parent = if built.is_empty() {
                "/".to_string()
            } else {
                built.clone()
            };
            built.push('/');
            built.push_str(seg);
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO dirs (path, parent, name, created_unix) VALUES (?1, ?2, ?3, ?4)",
                    params![built, parent, seg, now],
                )
                .map_err(|e| db_err("mkdir", e))?;
        }
        Ok(())
    }

    /// Insert or replace a file record (auto-creating missing parent directories).
    pub fn upsert_file(&self, rec: &PoolFileRecord) -> CoreResult<()> {
        let rpath = RemotePath::parse(&rec.path)?;
        if let Some(parent) = rpath.parent() {
            self.mkdir(&parent)?;
        }
        let (parent, name) = split_parent_name(&rpath);
        self.conn
            .execute(
                "INSERT INTO files (path, parent, name, size, modified_unix, member_id, remote_path, encrypted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(path) DO UPDATE SET
                   size = excluded.size,
                   modified_unix = excluded.modified_unix,
                   member_id = excluded.member_id,
                   remote_path = excluded.remote_path,
                   encrypted = excluded.encrypted",
                params![
                    rec.path,
                    parent,
                    name,
                    rec.size as i64,
                    rec.modified_unix,
                    rec.member_id,
                    rec.remote_path,
                    i32::from(rec.encrypted)
                ],
            )
            .map_err(|e| db_err("upsert_file", e))?;
        Ok(())
    }

    /// Look up one file record by virtual path.
    pub fn get_file(&self, path: &RemotePath) -> CoreResult<Option<PoolFileRecord>> {
        self.conn
            .query_row(
                "SELECT path, size, modified_unix, member_id, remote_path, encrypted FROM files WHERE path = ?1",
                params![path.as_str()],
                |r| {
                    Ok(PoolFileRecord {
                        path: r.get(0)?,
                        size: r.get::<_, i64>(1)?.max(0) as u64,
                        modified_unix: r.get(2)?,
                        member_id: r.get(3)?,
                        remote_path: r.get(4)?,
                        encrypted: r.get::<_, i32>(5)? != 0,
                    })
                },
            )
            .optional()
            .map_err(|e| db_err("get_file", e))
    }

    /// Check whether a backend object is already indexed under `member_id`.
    pub fn has_remote_path(&self, member_id: &str, remote_path: &str) -> CoreResult<bool> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM files WHERE member_id = ?1 AND remote_path = ?2",
                params![member_id, remote_path],
                |r| r.get(0),
            )
            .map_err(|e| db_err("has_remote_path", e))?;
        Ok(count > 0)
    }

    /// List direct children (directories and files) of `dir`.
    pub fn list(&self, dir: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let parent = dir.as_str();
        let mut out = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, name, created_unix FROM dirs WHERE parent = ?1 ORDER BY name COLLATE NOCASE")
                .map_err(|e| db_err("list_dirs_prep", e))?;
            let rows = stmt
                .query_map(params![parent], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
                })
                .map_err(|e| db_err("list_dirs", e))?;
            for row in rows.flatten() {
                if let Ok(path) = RemotePath::parse(&row.0) {
                    out.push(RemoteEntry {
                        name: row.1,
                        path,
                        kind: EntryKind::Directory,
                        size: Some(0),
                        modified: Utc.timestamp_opt(row.2, 0).single(),
                        permissions: None,
                        owner: None,
                    });
                }
            }
        }
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, name, size, modified_unix FROM files WHERE parent = ?1 ORDER BY name COLLATE NOCASE")
                .map_err(|e| db_err("list_files_prep", e))?;
            let rows = stmt
                .query_map(params![parent], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                    ))
                })
                .map_err(|e| db_err("list_files", e))?;
            for row in rows.flatten() {
                if let Ok(path) = RemotePath::parse(&row.0) {
                    out.push(RemoteEntry {
                        name: row.1,
                        path,
                        kind: EntryKind::File,
                        size: Some(row.2.max(0) as u64),
                        modified: row.3.and_then(|ts| Utc.timestamp_opt(ts, 0).single()),
                        permissions: None,
                        owner: None,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Fetch metadata for a single virtual file or directory path.
    pub fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let p = path.as_str();
        if p == "/" {
            return Ok(RemoteEntry {
                name: "/".to_string(),
                path: RemotePath::root(),
                kind: EntryKind::Directory,
                size: Some(0),
                modified: None,
                permissions: None,
                owner: None,
            });
        }
        if let Some(rec) = self.get_file(path)? {
            return Ok(RemoteEntry {
                name: path.file_name().to_string(),
                path: path.clone(),
                kind: EntryKind::File,
                size: Some(rec.size),
                modified: rec
                    .modified_unix
                    .and_then(|ts| Utc.timestamp_opt(ts, 0).single()),
                permissions: None,
                owner: None,
            });
        }
        let dir_ts: Option<i64> = self
            .conn
            .query_row("SELECT created_unix FROM dirs WHERE path = ?1", params![p], |r| r.get(0))
            .optional()
            .map_err(|e| db_err("stat_dir", e))?;
        if let Some(ts) = dir_ts {
            return Ok(RemoteEntry {
                name: path.file_name().to_string(),
                path: path.clone(),
                kind: EntryKind::Directory,
                size: Some(0),
                modified: Utc.timestamp_opt(ts, 0).single(),
                permissions: None,
                owner: None,
            });
        }
        Err(CoreError::NotFound {
            path: p.to_string(),
        })
    }

    /// Rename a file or directory (and all descendant paths) strictly inside the virtual index.
    pub fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let old = from.as_str();
        let new = to.as_str();
        if old == new {
            return Ok(());
        }
        if let Some(parent) = to.parent() {
            self.mkdir(&parent)?;
        }
        let (new_parent, new_name) = split_parent_name(to);
        if self.get_file(from)?.is_some() {
            self.conn
                .execute(
                    "UPDATE files SET path = ?1, parent = ?2, name = ?3 WHERE path = ?4",
                    params![new, new_parent, new_name, old],
                )
                .map_err(|e| db_err("rename_file", e))?;
            return Ok(());
        }
        let prefix = format!("{old}/");
        self.conn
            .execute(
                "UPDATE dirs SET path = ?1, parent = ?2, name = ?3 WHERE path = ?4",
                params![new, new_parent, new_name, old],
            )
            .map_err(|e| db_err("rename_dir", e))?;
        let dir_rows: Vec<(String, String)> = self
            .conn
            .prepare("SELECT path, parent FROM dirs WHERE path LIKE ?1")
            .and_then(|mut s| {
                s.query_map(params![format!("{prefix}%")], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map(|rows| rows.flatten().collect())
            })
            .map_err(|e| db_err("rename_subdirs_sel", e))?;
        for (dp, dpar) in dir_rows {
            let np = format!("{new}{}", &dp[old.len()..]);
            let npar = format!("{new}{}", &dpar[old.len()..]);
            self.conn
                .execute("UPDATE dirs SET path = ?1, parent = ?2 WHERE path = ?3", params![np, npar, dp])
                .map_err(|e| db_err("rename_subdir", e))?;
        }
        let file_rows: Vec<(String, String)> = self
            .conn
            .prepare("SELECT path, parent FROM files WHERE path LIKE ?1")
            .and_then(|mut s| {
                s.query_map(params![format!("{prefix}%")], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map(|rows| rows.flatten().collect())
            })
            .map_err(|e| db_err("rename_subfiles_sel", e))?;
        for (fp, fpar) in file_rows {
            let np = format!("{new}{}", &fp[old.len()..]);
            let npar = format!("{new}{}", &fpar[old.len()..]);
            self.conn
                .execute("UPDATE files SET path = ?1, parent = ?2 WHERE path = ?3", params![np, npar, fp])
                .map_err(|e| db_err("rename_subfile", e))?;
        }
        Ok(())
    }

    /// Remove a file or directory from the index and return affected backend file records.
    pub fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<Vec<PoolFileRecord>> {
        if let Some(rec) = self.get_file(path)? {
            self.conn
                .execute("DELETE FROM files WHERE path = ?1", params![path.as_str()])
                .map_err(|e| db_err("delete_file", e))?;
            return Ok(vec![rec]);
        }
        let p = path.as_str();
        let like = format!("{p}/%");
        let mut stmt = self
            .conn
            .prepare("SELECT path, size, modified_unix, member_id, remote_path, encrypted FROM files WHERE path LIKE ?1")
            .map_err(|e| db_err("select_rm_files", e))?;
        let victims: Vec<PoolFileRecord> = stmt
            .query_map(params![like], |r| {
                Ok(PoolFileRecord {
                    path: r.get(0)?,
                    size: r.get::<_, i64>(1)?.max(0) as u64,
                    modified_unix: r.get(2)?,
                    member_id: r.get(3)?,
                    remote_path: r.get(4)?,
                    encrypted: r.get::<_, i32>(5)? != 0,
                })
            })
            .map_err(|e| db_err("collect_rm_files", e))?
            .flatten()
            .collect();
        if !victims.is_empty() && !recursive {
            return Err(CoreError::PermissionDenied {
                path: p.to_string(),
            });
        }
        self.conn
            .execute("DELETE FROM files WHERE path LIKE ?1", params![like])
            .map_err(|e| db_err("delete_subfiles", e))?;
        self.conn
            .execute("DELETE FROM dirs WHERE path = ?1 OR path LIKE ?2", params![p, like])
            .map_err(|e| db_err("delete_dir", e))?;
        Ok(victims)
    }

    /// Return `(total_bytes, file_count)` grouped by `member_id`.
    pub fn member_usage_map(&self) -> CoreResult<HashMap<String, (u64, u64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT member_id, COALESCE(SUM(size), 0), COUNT(*) FROM files GROUP BY member_id")
            .map_err(|e| db_err("usage_prep", e))?;
        let mut map = HashMap::new();
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?.max(0) as u64,
                    r.get::<_, i64>(2)?.max(0) as u64,
                ))
            })
            .map_err(|e| db_err("usage_query", e))?;
        for row in rows.flatten() {
            map.insert(row.0, (row.1, row.2));
        }
        Ok(map)
    }
}
