//! Read-only SQLite loader for `storage-object`'s `telegram.db` (`gravspace` format).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gravbay_core::{CoreError, CoreResult, RemotePath, SecretString};
use rusqlite::{Connection, OpenFlags};
use tokio::sync::Mutex;

use super::gravspace::normalize_virtual_path;
use super::gravspace_crypto::{decode_hex, parse_uuid_bytes, pbkdf2_hmac_sha256, unwrap_tgk1};
use super::index::{DriveFileMeta, DriveIndex, DrivePart};

/// Stored KDF metadata from `storage-object`'s `telegram_keys` table.
#[derive(Debug, Clone)]
pub(super) struct GravspaceKeyMeta {
    pub(super) salt_hex: String,
    pub(super) kdf_iterations: u32,
}

/// Per-message `GVTG` decryption metadata looked up by Telegram message ID.
#[derive(Debug, Clone)]
pub(super) struct GvtgPartMeta {
    pub(super) file_uid: [u8; 16],
    pub(super) part_index: u16,
    pub(super) wrapped_dek: String,
    pub(super) key_version: i64,
}

/// Catalog loaded read-only from `storage-object`'s `telegram.db`.
#[derive(Debug, Clone, Default)]
pub(super) struct GravspaceCatalog {
    pub(super) index: DriveIndex,
    pub(super) keys: HashMap<i64, GravspaceKeyMeta>,
    pub(super) part_meta: HashMap<i32, GvtgPartMeta>,
    #[allow(dead_code)]
    pub(super) dek_cache: Arc<Mutex<HashMap<String, [u8; 32]>>>,
}

impl GravspaceCatalog {
    /// Resolve the 32-byte DEK for a `GVTG` part message using the cached derived KEK.
    pub(super) async fn resolve_dek(
        &self,
        msg_id: i32,
        passphrase: Option<&SecretString>,
    ) -> CoreResult<([u8; 32], [u8; 16], u16)> {
        let Some(meta) = self.part_meta.get(&msg_id) else {
            return Err(CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: format!("message {msg_id} is GVTG-encrypted but missing from telegram.db"),
            });
        };
        let Some(pass) = passphrase.filter(|s| !s.expose_secret().is_empty()) else {
            return Err(CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: "encryption passphrase is required to decrypt Gravspace files".to_string(),
            });
        };
        if let Some(cached) = self.dek_cache.lock().await.get(&meta.wrapped_dek).copied() {
            return Ok((cached, meta.file_uid, meta.part_index));
        }
        let Some(key_meta) = self.keys.get(&meta.key_version) else {
            return Err(CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: format!("key version {} not found in telegram.db", meta.key_version),
            });
        };
        let salt = decode_hex(&key_meta.salt_hex)?;
        let iters = key_meta.kdf_iterations;
        let pass_owned = pass.expose_secret().to_string();
        let wrapped = meta.wrapped_dek.clone();
        let dek: [u8; 32] = tokio::task::spawn_blocking(move || -> CoreResult<[u8; 32]> {
            let kek = pbkdf2_hmac_sha256(&pass_owned, &salt, iters);
            let raw = unwrap_tgk1(&kek, &wrapped)?;
            raw.as_slice().try_into().map_err(|_| CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: "invalid unwrapped DEK length".to_string(),
            })
        })
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("DEK unwrap task failed: {e}"),
        })??;
        self.dek_cache
            .lock()
            .await
            .insert(meta.wrapped_dek.clone(), dek);
        Ok((dek, meta.file_uid, meta.part_index))
    }
}

fn db_err(ctx: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::Config {
        message: format!("{ctx}: {e}"),
    }
}

/// Normalize Telegram peer channel IDs (`-100123456` ↔ `123456`) for matching `telegram_accounts`.
fn normalize_channel_id(id: i64) -> i64 {
    if id < -1_000_000_000_000 {
        -(id + 1_000_000_000_000)
    } else {
        id.abs()
    }
}

/// Load `telegram_keys`, `telegram_files`, and `telegram_file_parts` strictly read-only.
pub(super) fn load_gravspace_catalog(
    db_path: &Path,
    channel_id: Option<i64>,
    is_saved: bool,
) -> CoreResult<GravspaceCatalog> {
    if !db_path.is_file() {
        return Err(CoreError::Config {
            message: format!("storage-object DB not found: {}", db_path.display()),
        });
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)
        .map_err(|e| db_err("open storage-object telegram.db (read-only)", e))?;

    let mut keys = HashMap::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT version, salt_hex, kdf_iterations FROM telegram_keys")
    {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for row in rows.flatten() {
                keys.insert(
                    row.0,
                    GravspaceKeyMeta {
                        salt_hex: row.1,
                        kdf_iterations: u32::try_from(row.2.max(1)).unwrap_or(210_000),
                    },
                );
            }
        }
    }

    let wanted_cid = channel_id.map(normalize_channel_id);
    let mut allowed_accounts = std::collections::HashSet::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT id, storage_peer_type, storage_channel_id FROM telegram_accounts")
    {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for row in rows.flatten() {
                let (acct_id, peer_type, cid) = row;
                let matches = if is_saved {
                    peer_type == "saved_messages"
                } else if let Some(target) = wanted_cid {
                    normalize_channel_id(cid) == target
                } else {
                    true
                };
                if matches {
                    allowed_accounts.insert(acct_id);
                }
            }
        }
    }

    let mut parts_by_file: HashMap<i64, Vec<(i64, i32, u64)>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT file_id, part_index, telegram_message_id, plaintext_size
                 FROM telegram_file_parts
                 WHERE status = 'uploaded' AND telegram_message_id > 0
                 ORDER BY part_index ASC",
            )
            .map_err(|e| db_err("query telegram_file_parts", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| db_err("read telegram_file_parts", e))?;
        for row in rows.flatten() {
            let (fid, p_idx, msg_id, p_size) = row;
            if let Ok(mid) = i32::try_from(msg_id) {
                parts_by_file
                    .entry(fid)
                    .or_default()
                    .push((p_idx, mid, p_size.max(0) as u64));
            }
        }
    }

    let mut index = DriveIndex::default();
    let mut part_meta = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT id, file_uid, account_id, virtual_path, is_folder,
                        plaintext_size, is_encrypted, wrapped_dek, key_version, tg_msg_date
                 FROM telegram_files",
            )
            .map_err(|e| db_err("query telegram_files", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            })
            .map_err(|e| db_err("read telegram_files", e))?;
        for row in rows.flatten() {
            let (fid, uid_s, acct_id, vpath, is_folder, plain_sz, is_enc, wrapped_dek, key_ver, date) = row;
            if !allowed_accounts.is_empty() && !allowed_accounts.contains(&acct_id) {
                continue;
            }
            let path = normalize_virtual_path(&vpath);
            if is_folder {
                index.folders.insert(path.clone());
                if let Ok(rp) = RemotePath::parse(&path) {
                    index.ensure_parents(&rp);
                }
                continue;
            }
            let Some(raw_parts) = parts_by_file.remove(&fid) else {
                continue;
            };
            let parts: Vec<DrivePart> = raw_parts
                .iter()
                .map(|(p_idx, mid, sz)| DrivePart {
                    index: (*p_idx).max(0) as u32,
                    message_id: *mid,
                    size: *sz,
                })
                .collect();
            if is_enc && !wrapped_dek.is_empty() {
                if let Ok(uid_bytes) = parse_uuid_bytes(&uid_s) {
                    for (p_idx, mid, _) in &raw_parts {
                        part_meta.insert(
                            *mid,
                            GvtgPartMeta {
                                file_uid: uid_bytes,
                                part_index: (*p_idx).max(0) as u16,
                                wrapped_dek: wrapped_dek.clone(),
                                key_version: key_ver,
                            },
                        );
                    }
                }
            }
            let modified = (date > 0).then_some(date);
            if let Ok(rp) = RemotePath::parse(&path) {
                index.ensure_parents(&rp);
            }
            index.files.insert(
                path,
                DriveFileMeta {
                    size: plain_sz.max(0) as u64,
                    modified_unix: modified,
                    parts,
                    unmanaged: false,
                    sender_id: None,
                },
            );
        }
    }
    index.rebuild_runtime_indexes();
    Ok(GravspaceCatalog {
        index,
        keys,
        part_meta,
        dek_cache: Arc::new(Mutex::new(HashMap::new())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_storage_object_sqlite_schema_read_only() {
        let dir = std::env::temp_dir().join(format!("gravbay-gs-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("telegram.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE telegram_keys (version INTEGER PRIMARY KEY, salt_hex TEXT NOT NULL, kdf_iterations INTEGER NOT NULL);
             CREATE TABLE telegram_accounts (id INTEGER PRIMARY KEY, storage_peer_type TEXT NOT NULL, storage_channel_id INTEGER NOT NULL);
             CREATE TABLE telegram_files (id INTEGER PRIMARY KEY, file_uid TEXT NOT NULL, account_id INTEGER NOT NULL, virtual_path TEXT NOT NULL, is_folder BOOLEAN NOT NULL, plaintext_size INTEGER NOT NULL, is_encrypted BOOLEAN NOT NULL, wrapped_dek TEXT NOT NULL, key_version INTEGER NOT NULL, tg_msg_date INTEGER NOT NULL);
             CREATE TABLE telegram_file_parts (file_id INTEGER NOT NULL, part_index INTEGER NOT NULL, telegram_message_id INTEGER NOT NULL, plaintext_size INTEGER NOT NULL, status TEXT NOT NULL);
             INSERT INTO telegram_keys VALUES (1, '00112233445566778899aabbccddeeff', 1000);
             INSERT INTO telegram_accounts VALUES (1, 'channel', 6041034640);
             INSERT INTO telegram_files VALUES (10, '550e8400-e29b-41d4-a716-446655440000', 1, 'backups/db.sql', 0, 1024, 1, 'tgk1:aa:bb', 1, 1700000000);
             INSERT INTO telegram_file_parts VALUES (10, 0, 42, 1024, 'uploaded');",
        )
        .unwrap();
        drop(conn);

        let cat = load_gravspace_catalog(&db, Some(-1006041034640), false).unwrap();
        assert!(cat.index.folders.contains("/backups"));
        assert!(cat.index.files.contains_key("/backups/db.sql"));
        assert!(cat.part_meta.contains_key(&42));
        assert_eq!(cat.keys.get(&1).map(|k| k.kdf_iterations), Some(1000));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
