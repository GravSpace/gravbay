//! SQLite snapshot codec (`.db.gz` + optional `GBE1` envelope) with legacy JSON fallback.

use std::io::{Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use gravbay_core::{CoreError, CoreResult, SecretString};
use rusqlite::Connection;

use super::crypto::{decrypt_all_bytes, encrypt_bytes, is_encrypted_prefix};
use super::index::DriveIndex;
use super::index_cache::decode_manifest_auto;
use super::index_sql::{
    get_meta, open_index_db, read_index_from_conn, read_topics, save_full_state, save_topics,
};

pub(super) const SNAPSHOT_DB_GZ_FILENAME: &str = "gravbay_index.db.gz";
pub(super) const SNAPSHOT_DB_GZ_ENC_FILENAME: &str = "gravbay_index.db.gz.enc";

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Format detected when decoding a pinned remote snapshot message.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SnapshotFormat {
    SqliteDbGz,
    SqliteDbGzEncrypted,
    LegacyJson,
}

/// Decoded remote snapshot ready to reconcile with local cache.
pub(super) struct DecodedSnapshot {
    #[cfg(test)]
    pub(super) format: SnapshotFormat,
    pub(super) index: DriveIndex,
    pub(super) topics: Vec<(i32, String)>,
}

/// Return the remote filename to use when uploading a snapshot.
pub(super) fn snapshot_filename(encrypted: bool) -> &'static str {
    if encrypted {
        SNAPSHOT_DB_GZ_ENC_FILENAME
    } else {
        SNAPSHOT_DB_GZ_FILENAME
    }
}

/// Export the local SQLite database via `VACUUM INTO`, gzip-compress it, and optionally
/// wrap it with the `GBE1` AES-256-GCM envelope.
pub(super) fn export_snapshot_db_gz(
    db_path: &Path,
    passphrase: Option<&SecretString>,
) -> CoreResult<Vec<u8>> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_db = std::env::temp_dir().join(format!(
        "gravbay-tg-snap-{}-{nanos}.db",
        std::process::id()
    ));
    let tmp_str = tmp_db.to_string_lossy().replace('\'', "''");
    let conn = open_index_db(db_path)?;
    let vacuum_res = conn.execute_batch(&format!("VACUUM INTO '{tmp_str}';"));
    drop(conn);
    if let Err(err) = vacuum_res {
        let _ = std::fs::remove_file(&tmp_db);
        return Err(CoreError::Config {
            message: format!("failed to snapshot Telegram SQLite db: {err}"),
        });
    }
    let raw_bytes = std::fs::read(&tmp_db);
    let _ = std::fs::remove_file(&tmp_db);
    let raw_bytes = raw_bytes.map_err(|e| CoreError::Config {
        message: format!("failed to read Telegram SQLite snapshot: {e}"),
    })?;

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&raw_bytes)
        .map_err(|e| CoreError::Connection {
            message: format!("failed to gzip Telegram SQLite snapshot: {e}"),
        })?;
    let gz = encoder.finish().map_err(|e| CoreError::Connection {
        message: format!("failed to finalize gzip snapshot: {e}"),
    })?;

    if let Some(pass) = passphrase {
        encrypt_bytes(&gz, pass)
    } else {
        Ok(gz)
    }
}

/// Decode a remote snapshot (`GBE1` `.db.gz.enc`, `.db.gz`, legacy `.json.gz`, or plain `.json`).
pub(super) fn decode_snapshot_auto(
    bytes: &[u8],
    passphrase: Option<&SecretString>,
) -> CoreResult<DecodedSnapshot> {
    let _was_encrypted = is_encrypted_prefix(bytes);
    let plain = if _was_encrypted {
        let Some(pass) = passphrase else {
            return Err(CoreError::AuthFailed {
                target: "Telegram Drive".to_string(),
                reason: "encrypted snapshot requires passphrase in OS keychain".to_string(),
            });
        };
        decrypt_all_bytes(bytes, pass)?
    } else {
        bytes.to_vec()
    };

    if plain.starts_with(&GZIP_MAGIC) {
        let mut decoder = GzDecoder::new(plain.as_slice());
        let mut inflated = Vec::new();
        decoder
            .read_to_end(&mut inflated)
            .map_err(|e| CoreError::Connection {
                message: format!("failed to decompress Telegram snapshot: {e}"),
            })?;
        if inflated.starts_with(SQLITE_MAGIC) {
            let (index, topics) = load_sqlite_snapshot_bytes(&inflated)?;
            return Ok(DecodedSnapshot {
                #[cfg(test)]
                format: if _was_encrypted {
                    SnapshotFormat::SqliteDbGzEncrypted
                } else {
                    SnapshotFormat::SqliteDbGz
                },
                index,
                topics,
            });
        }
        let index = DriveIndex::from_json(&inflated)?;
        return Ok(DecodedSnapshot {
            #[cfg(test)]
            format: SnapshotFormat::LegacyJson,
            index,
            topics: Vec::new(),
        });
    }

    if plain.starts_with(SQLITE_MAGIC) {
        let (index, topics) = load_sqlite_snapshot_bytes(&plain)?;
        return Ok(DecodedSnapshot {
            #[cfg(test)]
            format: if _was_encrypted {
                SnapshotFormat::SqliteDbGzEncrypted
            } else {
                SnapshotFormat::SqliteDbGz
            },
            index,
            topics,
        });
    }

    let index = decode_manifest_auto(&plain)?;
    Ok(DecodedSnapshot {
        #[cfg(test)]
        format: SnapshotFormat::LegacyJson,
        index,
        topics: Vec::new(),
    })
}

fn load_sqlite_snapshot_bytes(bytes: &[u8]) -> CoreResult<(DriveIndex, Vec<(i32, String)>)> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "gravbay-tg-import-{}-{nanos}.db",
        std::process::id()
    ));
    std::fs::write(&tmp, bytes).map_err(|e| CoreError::Config {
        message: format!("failed to stage snapshot db: {e}"),
    })?;
    let res = (|| {
        let conn = Connection::open(&tmp).map_err(|e| CoreError::Connection {
            message: format!("failed to open snapshot db: {e}"),
        })?;
        let check: String = conn
            .query_row("PRAGMA quick_check;", [], |r| r.get(0))
            .map_err(|e| CoreError::Connection {
                message: format!("failed to verify snapshot integrity: {e}"),
            })?;
        if !check.eq_ignore_ascii_case("ok") {
            return Err(CoreError::Connection {
                message: format!("snapshot SQLite integrity check failed: {check}"),
            });
        }
        let cursor = get_meta(&conn, "last_synced_msg_id")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(0);
        let idx = read_index_from_conn(&conn, cursor);
        let topics = read_topics(&conn);
        Ok((idx, topics))
    })();
    let _ = std::fs::remove_file(&tmp);
    res
}

/// Persist a decoded remote snapshot into the local SQLite cache.
pub(super) fn write_snapshot_to_local_db(
    db_path: &Path,
    target_key: &str,
    role_label: &str,
    snapshot_msg_id: Option<i32>,
    decoded: &DecodedSnapshot,
) -> CoreResult<()> {
    save_full_state(
        db_path,
        target_key,
        role_label,
        snapshot_msg_id,
        0,
        &decoded.index,
    )?;
    if !decoded.topics.is_empty() {
        save_topics(db_path, &decoded.topics)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use gravbay_core::{RemotePath, SecretString};

    use super::{
        decode_snapshot_auto, export_snapshot_db_gz, snapshot_filename, SnapshotFormat,
    };
    use crate::telegram::index::{DriveFileMeta, DriveIndex, DrivePart};
    use crate::telegram::index_cache::encode_manifest_gz;
    use crate::telegram::index_sql::{save_full_state, save_topics};

    fn sample_index() -> DriveIndex {
        let mut idx = DriveIndex::default();
        idx.last_synced_msg_id = 42;
        let p = RemotePath::parse("/Docs/plan.md").unwrap_or_else(|_| RemotePath::root());
        idx.upsert_file(
            &p,
            DriveFileMeta {
                size: 512,
                modified_unix: Some(1_700_000_000),
                parts: vec![DrivePart {
                    index: 0,
                    message_id: 42,
                    size: 512,
                }],
                unmanaged: false,
                sender_id: Some(7),
            },
        );
        idx
    }

    #[test]
    fn sqlite_snapshot_roundtrip_plain_encrypted_and_legacy() {
        let db = std::env::temp_dir().join(format!(
            "gravbay-tg-snap-test-{}.db",
            std::process::id()
        ));
        let idx = sample_index();
        assert!(save_full_state(&db, "peer:-1", "owner_admin", Some(10), 0, &idx).is_ok());
        assert!(save_topics(&db, &[(5, "Invoices".to_string())]).is_ok());

        let plain_gz = export_snapshot_db_gz(&db, None).expect("export plain");
        assert_eq!(snapshot_filename(false), "gravbay_index.db.gz");
        let dec = decode_snapshot_auto(&plain_gz, None).expect("decode plain");
        assert_eq!(dec.format, SnapshotFormat::SqliteDbGz);
        assert_eq!(dec.index, idx);
        assert_eq!(dec.topics, vec![(5, "Invoices".to_string())]);

        let pass = SecretString::new("secret-pass".to_string());
        let enc_gz = export_snapshot_db_gz(&db, Some(&pass)).expect("export enc");
        assert_eq!(snapshot_filename(true), "gravbay_index.db.gz.enc");
        assert!(decode_snapshot_auto(&enc_gz, None).is_err());
        let dec_enc = decode_snapshot_auto(&enc_gz, Some(&pass)).expect("decode enc");
        assert_eq!(dec_enc.format, SnapshotFormat::SqliteDbGzEncrypted);
        assert_eq!(dec_enc.index, idx);

        let legacy_gz = encode_manifest_gz(&idx).expect("legacy gz");
        let dec_legacy = decode_snapshot_auto(&legacy_gz, None).expect("decode legacy");
        assert_eq!(dec_legacy.format, SnapshotFormat::LegacyJson);
        assert_eq!(dec_legacy.index, idx);

        assert!(decode_snapshot_auto(b"corrupted-bytes", None).is_err());

        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(db.with_extension("db-wal"));
        let _ = std::fs::remove_file(db.with_extension("db-shm"));
    }
}
