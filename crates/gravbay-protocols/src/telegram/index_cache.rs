//! Legacy gzip JSON manifest decoder and local SQLite cache path helper.
//!
//! Active SQLite schema v2 storage and incremental mutations live in `index_sql.rs`,
//! and `.db.gz` snapshot export/import lives in `snapshot.rs`.

use std::io::Read;
use std::path::PathBuf;

use flate2::read::GzDecoder;
use gravbay_core::{CoreError, CoreResult};

use super::auth::session_file_path;
use super::index::DriveIndex;

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Encode a `DriveIndex` as gzip-compressed JSON (used by legacy compatibility tests).
#[cfg(test)]
pub(super) fn encode_manifest_gz(index: &DriveIndex) -> CoreResult<Vec<u8>> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    let raw = index.to_json()?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&raw)
        .map_err(|e| CoreError::Connection {
            message: format!("failed to compress Telegram Drive manifest: {e}"),
        })?;
    encoder.finish().map_err(|e| CoreError::Connection {
        message: format!("failed to finalize compressed manifest: {e}"),
    })
}

/// Decode either a legacy gzip manifest (`gravbay_index.json.gz`) or plain JSON manifest.
pub(super) fn decode_manifest_auto(bytes: &[u8]) -> CoreResult<DriveIndex> {
    if bytes.starts_with(&GZIP_MAGIC) {
        let mut decoder = GzDecoder::new(bytes);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| CoreError::Connection {
                message: format!("failed to decompress Telegram Drive manifest: {e}"),
            })?;
        DriveIndex::from_json(&out)
    } else {
        DriveIndex::from_json(bytes)
    }
}

/// Return `<config_dir>/telegram/<safe_id>.db` for a bookmark's local index cache.
pub(super) fn index_db_path(bookmark_id: &str) -> PathBuf {
    session_file_path(bookmark_id).with_extension("db")
}

#[cfg(test)]
mod tests {
    use gravbay_core::RemotePath;

    use super::{decode_manifest_auto, encode_manifest_gz};
    use crate::telegram::index::{DriveFileMeta, DriveIndex, DrivePart};

    #[test]
    fn gzip_and_legacy_plain_json_decode_cleanly() {
        let mut idx = DriveIndex::default();
        idx.last_synced_msg_id = 77;
        let path = RemotePath::parse("/Docs/spec.pdf").unwrap_or_else(|_| RemotePath::root());
        idx.upsert_file(
            &path,
            DriveFileMeta {
                size: 1024,
                modified_unix: Some(1_700_000_000),
                parts: vec![DrivePart {
                    index: 0,
                    message_id: 77,
                    size: 1024,
                }],
                unmanaged: false,
                sender_id: Some(9),
            },
        );
        let gz = encode_manifest_gz(&idx).unwrap_or_default();
        assert!(gz.starts_with(&[0x1f, 0x8b]));
        assert_eq!(decode_manifest_auto(&gz).ok(), Some(idx.clone()));

        let plain = idx.to_json().unwrap_or_default();
        assert_eq!(decode_manifest_auto(&plain).ok(), Some(idx));
    }
}
