//! Root folder path normalization and resolution for Google Drive.

use gravbay_core::CoreResult;

use super::api::{create_folder, find_child};

/// Parse the configured `root_folder` setting into Drive folder segments.
///
/// - Empty/whitespace falls back to `["gravbay"]` for backward compatibility.
/// - `"/"` (or slash-only input) returns an empty slice to browse My Drive `"root"` directly.
/// - Nested paths like `"/Work/Backups/"` normalize into `["Work", "Backups"]`.
pub(super) fn parse_root_segments(raw: &str) -> Vec<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return vec!["gravbay"];
    }
    let mut segments = Vec::new();
    for part in trimmed.split(['/', '\\']) {
        match part.trim() {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            seg => segments.push(seg),
        }
    }
    segments
}

/// Resolve the configured root folder path starting at My Drive `"root"`.
///
/// Returns `"root"` directly when `raw_root` resolves to top-level My Drive (`"/"`),
/// otherwise walks each segment (choosing the oldest match when duplicates exist) and
/// creates missing folders.
pub(super) async fn resolve_root_folder(
    http: &reqwest::Client,
    token: &str,
    raw_root: &str,
) -> CoreResult<String> {
    let segments = parse_root_segments(raw_root);
    if segments.is_empty() {
        return Ok("root".to_string());
    }
    let mut cur_id = "root".to_string();
    for seg in segments {
        cur_id = match find_child(http, token, &cur_id, seg, true).await? {
            Some(f) => f.id,
            None => create_folder(http, token, &cur_id, seg).await?.id,
        };
    }
    Ok(cur_id)
}
