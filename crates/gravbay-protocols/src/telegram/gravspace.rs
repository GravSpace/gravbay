//! Compatibility parser for `storage-object` (`gravspace`) Telegram message captions and manifests.

use serde::Deserialize;

use gravbay_core::RemotePath;

use super::index::{DriveFileMeta, DriveIndex, DrivePart, INBOX_DIR};

/// Prefix for `storage-object` uploaded file part captions.
pub(super) const GRAVSPACE_CAPTION_PREFIX: &str = "gravspace:";
/// Prefix for `storage-object` multi-part manifest document captions.
pub(super) const GRAVSPACE_MANIFEST_PREFIX: &str = "gravspace-manifest:";

/// Parsed metadata from a `gravspace:<file_uid>:<part_index>:<total_parts>:<enc|raw>` caption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GravspaceCaption {
    pub(super) file_uid: String,
    pub(super) part_index: u16,
    pub(super) total_parts: u16,
    pub(super) encrypted: bool,
}

/// Plaintext JSON manifest uploaded by `storage-object` when `total_parts > 1` and unencrypted.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct GravspaceManifest {
    #[allow(dead_code)]
    pub(super) version: u8,
    #[allow(dead_code)]
    pub(super) file_uid: String,
    #[allow(dead_code)]
    pub(super) name: String,
    pub(super) virtual_path: String,
    pub(super) plaintext_size: u64,
    #[serde(default)]
    pub(super) is_encrypted: bool,
    #[allow(dead_code)]
    #[serde(default)]
    pub(super) wrapped_dek: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub(super) key_version: i64,
    pub(super) parts: Vec<GravspaceManifestPart>,
}

/// One part entry inside a `storage-object` `.tgmanifest.json` file.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct GravspaceManifestPart {
    pub(super) part_index: u16,
    pub(super) telegram_message_id: i64,
    pub(super) plaintext_size: u64,
}

/// Return `true` when `text` marks a `storage-object` manifest message (hidden from directory listing).
pub(super) fn is_gravspace_manifest_caption(text: &str) -> bool {
    text.trim_start().starts_with(GRAVSPACE_MANIFEST_PREFIX)
}

/// Return `true` when `name` looks like a `storage-object` manifest filename.
pub(super) fn is_gravspace_manifest_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".tgmanifest.json") || lower.ends_with(".tgmanifest.json.enc")
}

/// Parse a `gravspace:<file_uid>:<part_index>:<total_parts>:<enc|raw>` caption.
pub(super) fn parse_gravspace_caption(text: &str) -> Option<GravspaceCaption> {
    let body = text.trim().strip_prefix(GRAVSPACE_CAPTION_PREFIX)?;
    let mut parts = body.split(':');
    let file_uid = parts.next()?.trim();
    let part_s = parts.next()?.trim();
    let total_s = parts.next()?.trim();
    let mode_s = parts.next()?.trim();
    if parts.next().is_some() || file_uid.is_empty() {
        return None;
    }
    let part_index: u16 = part_s.parse().ok()?;
    let total_parts: u16 = total_s.parse().ok()?;
    if total_parts == 0 || part_index >= total_parts {
        return None;
    }
    let encrypted = match mode_s {
        "enc" => true,
        "raw" => false,
        _ => return None,
    };
    Some(GravspaceCaption {
        file_uid: file_uid.to_string(),
        part_index,
        total_parts,
        encrypted,
    })
}

/// Strip `.part001of003.tgenc` / `.part001of003.bin` / `.tgenc` suffixes from a Telegram filename.
pub(super) fn strip_gravspace_suffix(name: &str) -> String {
    let base = name
        .strip_suffix(".tgenc")
        .or_else(|| name.strip_suffix(".bin"))
        .unwrap_or(name);
    if let Some((stem, tail)) = base.rsplit_once(".part") {
        if let Some((idx_s, tot_s)) = tail.split_once("of") {
            let digits = !idx_s.is_empty()
                && !tot_s.is_empty()
                && idx_s.bytes().all(|b| b.is_ascii_digit())
                && tot_s.bytes().all(|b| b.is_ascii_digit());
            if digits && !stem.is_empty() {
                return stem.to_string();
            }
        }
    }
    base.to_string()
}

/// Normalize a `storage-object` `virtual_path` into a Gravbay absolute path (`"/foo/bar"`).
pub(super) fn normalize_virtual_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    }
}

/// Parse a plaintext `.tgmanifest.json` payload into a [`GravspaceManifest`].
#[allow(dead_code)]
pub(super) fn parse_gravspace_manifest_json(bytes: &[u8]) -> Option<GravspaceManifest> {
    serde_json::from_slice(bytes).ok()
}

/// Insert or merge one `gravspace:*` message part into a channel-only [`DriveIndex`] under `/Inbox`.
pub(super) fn merge_gravspace_part(
    index: &mut DriveIndex,
    caption: &GravspaceCaption,
    msg_id: i32,
    raw_file_name: &str,
    part_size: u64,
    modified_unix: Option<i64>,
) -> bool {
    let display_name = strip_gravspace_suffix(raw_file_name);
    let safe_name = display_name.replace(['/', '\\', '\0', '\r', '\n'], "_");
    let tag = &caption.file_uid[..caption.file_uid.len().min(8)];
    let path = if caption.total_parts > 1 {
        format!("{INBOX_DIR}/{safe_name}")
    } else if index.files.contains_key(&format!("{INBOX_DIR}/{safe_name}")) {
        format!("{INBOX_DIR}/{safe_name}-{tag}")
    } else {
        format!("{INBOX_DIR}/{safe_name}")
    };
    if let Ok(rp) = RemotePath::parse(&path) {
        index.ensure_parents(&rp);
    }
    let new_part = DrivePart {
        index: u32::from(caption.part_index),
        message_id: msg_id,
        size: part_size,
    };
    let entry = index.files.entry(path).or_insert_with(|| DriveFileMeta {
        size: 0,
        modified_unix,
        parts: Vec::new(),
        unmanaged: true,
        sender_id: None,
    });
    if entry.parts.iter().any(|p| p.message_id == msg_id) {
        return false;
    }
    entry.parts.push(new_part);
    entry.parts.sort_by_key(|p| p.index);
    entry.size = entry.parts.iter().map(|p| p.size).sum();
    if modified_unix > entry.modified_unix {
        entry.modified_unix = modified_unix;
    }
    index.rebuild_runtime_indexes();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gravspace_captions_and_strips_suffixes() {
        let c = parse_gravspace_caption("gravspace:550e8400-e29b-41d4-a716-446655440000:0:3:enc")
            .expect("valid enc caption");
        assert_eq!(c.part_index, 0);
        assert_eq!(c.total_parts, 3);
        assert!(c.encrypted);

        let raw = parse_gravspace_caption("gravspace:abc-123:2:3:raw").expect("valid raw");
        assert!(!raw.encrypted);
        assert_eq!(raw.part_index, 2);

        assert!(parse_gravspace_caption("gravspace:abc:3:3:raw").is_none());
        assert!(parse_gravspace_caption("gravspace:abc:0:0:raw").is_none());
        assert!(parse_gravspace_caption("gravspace:abc:0:1:unknown").is_none());
        assert!(is_gravspace_manifest_caption("gravspace-manifest:abc"));
        assert!(is_gravspace_manifest_filename("abc.tgmanifest.json.enc"));
        assert_eq!(
            strip_gravspace_suffix("backup.tar.zst.part001of003.tgenc"),
            "backup.tar.zst"
        );
        assert_eq!(strip_gravspace_suffix("movie.mp4.part002of002.bin"), "movie.mp4");
        assert_eq!(strip_gravspace_suffix("photo.jpg.tgenc"), "photo.jpg");
    }

    #[test]
    fn merges_multipart_gravspace_captions_and_parses_manifest() {
        let mut idx = DriveIndex::default();
        let p0 = parse_gravspace_caption("gravspace:uid-1:0:2:raw").unwrap();
        let p1 = parse_gravspace_caption("gravspace:uid-1:1:2:raw").unwrap();
        assert!(merge_gravspace_part(&mut idx, &p1, 20, "big.iso.part002of002.bin", 50, Some(2)));
        assert!(merge_gravspace_part(&mut idx, &p0, 10, "big.iso.part001of002.bin", 100, Some(1)));
        let meta = idx.files.get("/Inbox/big.iso").expect("merged file");
        assert_eq!(meta.size, 150);
        assert_eq!(meta.parts[0].message_id, 10);
        assert_eq!(meta.parts[1].message_id, 20);

        let json = br#"{"version":1,"file_uid":"u1","name":"a.bin","virtual_path":"docs/a.bin","plaintext_size":10,"parts":[{"part_index":0,"telegram_message_id":5,"plaintext_size":10}]}"#;
        let m = parse_gravspace_manifest_json(json).expect("manifest json");
        assert_eq!(normalize_virtual_path(&m.virtual_path), "/docs/a.bin");
    }
}
