//! Human-readable Telegram Drive message captions, UTF-16 formatting entities,
//! and backward-compatible metadata parsing for disaster recovery.

use grammers_tl_types as tl;
use gravbay_core::entry::format_bytes;
use serde::{Deserialize, Serialize};

pub(super) const CAPTION_MARKER: &str = "gravbay:v1";
pub(super) const LEGACY_CAPTION_PREFIX: &str = "gravbay:v1 ";
const SIZE_LABEL: &str = "Size:";
const PART_LABEL: &str = "Part:";
const MAX_CAPTION_UTF16: usize = 1024;

/// Structured caption metadata stored alongside every uploaded file part for recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CaptionMeta {
    pub(super) path: String,
    pub(super) size: u64,
    pub(super) part: u32,
    pub(super) parts: u32,
    pub(super) part_size: u64,
}

/// Rendered caption text paired with Telegram UTF-16 formatting entities.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FormattedCaption {
    pub(super) text: String,
    pub(super) entities: Vec<tl::enums::MessageEntity>,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn sanitize_path(path: &str) -> String {
    path.replace(['\r', '\n'], " ")
}

fn truncate_path_tail(path: &str, budget_utf16: usize) -> String {
    if utf16_len(path) <= budget_utf16 {
        return path.to_string();
    }
    if budget_utf16 <= 3 {
        return "...".chars().take(budget_utf16).collect();
    }
    let keep = budget_utf16 - 3;
    let mut used = 0_usize;
    let mut rev_chars = Vec::new();
    for ch in path.chars().rev() {
        let len = ch.len_utf16();
        if used + len > keep {
            break;
        }
        used += len;
        rev_chars.push(ch);
    }
    rev_chars.reverse();
    let tail: String = rev_chars.into_iter().collect();
    format!("...{tail}")
}

fn format_size_line(size: u64) -> String {
    if size == 0 {
        format!("{SIZE_LABEL} 0 B")
    } else {
        format!("{SIZE_LABEL} {} ({size} B)", format_bytes(size))
    }
}

fn format_part_line(meta: &CaptionMeta) -> Option<String> {
    if meta.parts <= 1 {
        return None;
    }
    let part_num = meta.part.saturating_add(1);
    let size_text = if meta.part_size == 0 {
        "0 B".to_string()
    } else {
        format!("{}, {} B", format_bytes(meta.part_size), meta.part_size)
    };
    Some(format!(
        "{PART_LABEL} {part_num}/{} ({size_text})",
        meta.parts
    ))
}

fn push_line(text: &mut String, cursor: &mut usize, line: &str) {
    if !text.is_empty() {
        text.push('\n');
        *cursor += 1;
    }
    text.push_str(line);
    *cursor += utf16_len(line);
}

fn push_entity_bold(entities: &mut Vec<tl::enums::MessageEntity>, offset: usize, len: usize) {
    if let (Ok(offset), Ok(length)) = (i32::try_from(offset), i32::try_from(len)) {
        entities.push(tl::enums::MessageEntity::Bold(
            tl::types::MessageEntityBold { offset, length },
        ));
    }
}

fn push_entity_code(entities: &mut Vec<tl::enums::MessageEntity>, offset: usize, len: usize) {
    if let (Ok(offset), Ok(length)) = (i32::try_from(offset), i32::try_from(len)) {
        entities.push(tl::enums::MessageEntity::Code(
            tl::types::MessageEntityCode { offset, length },
        ));
    }
}

fn push_entity_italic(entities: &mut Vec<tl::enums::MessageEntity>, offset: usize, len: usize) {
    if let (Ok(offset), Ok(length)) = (i32::try_from(offset), i32::try_from(len)) {
        entities.push(tl::enums::MessageEntity::Italic(
            tl::types::MessageEntityItalic { offset, length },
        ));
    }
}

/// Format file metadata into a human-readable caption with UTF-16 Telegram entities.
pub(super) fn format_caption_message(meta: &CaptionMeta) -> FormattedCaption {
    let size_line = format_size_line(meta.size);
    let part_line = format_part_line(meta);
    let fixed_utf16 = 1
        + utf16_len(&size_line)
        + part_line.as_deref().map_or(0, |l| 1 + utf16_len(l))
        + 1
        + utf16_len(CAPTION_MARKER);
    let budget = MAX_CAPTION_UTF16.saturating_sub(fixed_utf16);
    let path = truncate_path_tail(&sanitize_path(&meta.path), budget);

    let mut text = String::new();
    let mut entities = Vec::with_capacity(4);
    let mut cursor = 0_usize;

    let path_len = utf16_len(&path);
    push_line(&mut text, &mut cursor, &path);
    if path_len > 0 {
        push_entity_code(&mut entities, 0, path_len);
    }

    let size_offset = cursor + 1;
    push_line(&mut text, &mut cursor, &size_line);
    push_entity_bold(&mut entities, size_offset, utf16_len(SIZE_LABEL));

    if let Some(ref line) = part_line {
        let part_offset = cursor + 1;
        push_line(&mut text, &mut cursor, line);
        push_entity_bold(&mut entities, part_offset, utf16_len(PART_LABEL));
    }

    let marker_offset = cursor + 1;
    push_line(&mut text, &mut cursor, CAPTION_MARKER);
    push_entity_italic(&mut entities, marker_offset, utf16_len(CAPTION_MARKER));

    FormattedCaption { text, entities }
}

fn parse_exact_bytes(val: &str) -> Option<u64> {
    let trimmed = val.trim();
    if trimmed == "0 B" {
        return Some(0);
    }
    let (_, rest) = trimmed.rsplit_once('(')?;
    let digits = rest.strip_suffix(" B)")?;
    digits.parse::<u64>().ok()
}

fn parse_part_line(val: &str) -> Option<(u32, u32, u64)> {
    let (ratio, rest) = val.trim().split_once(' ')?;
    let (idx_s, total_s) = ratio.split_once('/')?;
    let idx_1: u32 = idx_s.parse().ok()?;
    let total: u32 = total_s.parse().ok()?;
    if total == 0 || idx_1 == 0 || idx_1 > total {
        return None;
    }
    let inner = rest.trim().strip_prefix('(')?.strip_suffix(" B)")?;
    let digits = match inner.rsplit_once(", ") {
        Some((_, tail)) => tail,
        None => inner,
    };
    let part_size = digits.parse::<u64>().ok()?;
    Some((idx_1 - 1, total, part_size))
}

/// Parse either the readable multi-line caption format or the legacy `gravbay:v1 {...}` JSON.
pub(super) fn parse_caption(text: &str) -> Option<CaptionMeta> {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix(LEGACY_CAPTION_PREFIX) {
        return serde_json::from_str(rest).ok();
    }
    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 3 || lines.last().copied() != Some(CAPTION_MARKER) {
        return None;
    }
    let path = lines[0].to_string();
    if path.is_empty() {
        return None;
    }
    let mut size: Option<u64> = None;
    let mut part_info: Option<(u32, u32, u64)> = None;
    for line in &lines[1..lines.len() - 1] {
        if let Some(val) = line.strip_prefix(SIZE_LABEL) {
            size = Some(parse_exact_bytes(val)?);
        } else if let Some(val) = line.strip_prefix(PART_LABEL) {
            part_info = Some(parse_part_line(val)?);
        }
    }
    let size = size?;
    let (part, parts, part_size) = part_info.unwrap_or((0, 1, size));
    Some(CaptionMeta {
        path,
        size,
        part,
        parts,
        part_size,
    })
}

#[cfg(test)]
mod tests {
    use grammers_tl_types as tl;

    use super::{format_caption_message, parse_caption, utf16_len, CaptionMeta, MAX_CAPTION_UTF16};

    #[test]
    fn single_part_format_is_readable_and_roundtrips() {
        let meta = CaptionMeta {
            path: "/gravbay/gravbay-0.1.0-beta.2-macos-arm64.dmg".to_string(),
            size: 18_678_968,
            part: 0,
            parts: 1,
            part_size: 18_678_968,
        };
        let rendered = format_caption_message(&meta);
        assert_eq!(
            rendered.text,
            "/gravbay/gravbay-0.1.0-beta.2-macos-arm64.dmg\nSize: 17.8 MB (18678968 B)\ngravbay:v1"
        );
        assert!(!rendered.text.contains("Part:"));
        assert!(!rendered.text.contains('{'));
        assert_eq!(parse_caption(&rendered.text), Some(meta));
        assert_eq!(rendered.entities.len(), 3);
        assert!(matches!(
            rendered.entities[0],
            tl::enums::MessageEntity::Code(_)
        ));
        assert!(matches!(
            rendered.entities[1],
            tl::enums::MessageEntity::Bold(_)
        ));
        assert!(matches!(
            rendered.entities[2],
            tl::enums::MessageEntity::Italic(_)
        ));
    }

    #[test]
    fn empty_and_multipart_captions_roundtrip() {
        let empty = CaptionMeta {
            path: "/Docs/empty.txt".to_string(),
            size: 0,
            part: 0,
            parts: 1,
            part_size: 0,
        };
        let rendered_empty = format_caption_message(&empty);
        assert_eq!(
            rendered_empty.text,
            "/Docs/empty.txt\nSize: 0 B\ngravbay:v1"
        );
        assert_eq!(parse_caption(&rendered_empty.text), Some(empty));

        let part0 = CaptionMeta {
            path: "/Videos/movie.mkv".to_string(),
            size: 3_328_599_654,
            part: 0,
            parts: 2,
            part_size: 1_992_294_400,
        };
        let rendered_p0 = format_caption_message(&part0);
        assert!(rendered_p0
            .text
            .contains("Part: 1/2 (1.9 GB, 1992294400 B)"));
        assert_eq!(parse_caption(&rendered_p0.text), Some(part0));
        assert_eq!(rendered_p0.entities.len(), 4);
    }

    #[test]
    fn legacy_json_caption_remains_parseable() {
        let legacy = r#"gravbay:v1 {"path":"/gravbay/gravbay-0.1.0-beta.2-macos-arm64.dmg","size":18678968,"part":0,"parts":1,"part_size":18678968}"#;
        assert_eq!(
            parse_caption(legacy),
            Some(CaptionMeta {
                path: "/gravbay/gravbay-0.1.0-beta.2-macos-arm64.dmg".to_string(),
                size: 18_678_968,
                part: 0,
                parts: 1,
                part_size: 18_678_968,
            })
        );
        assert_eq!(parse_caption("just a regular Telegram message"), None);
    }

    #[test]
    fn long_unicode_path_respects_utf16_limit_and_entities_stay_in_bounds() {
        let meta = CaptionMeta {
            path: format!("/📁/{}/report.pdf", "🚀".repeat(700)),
            size: 4096,
            part: 1,
            parts: 2,
            part_size: 2048,
        };
        let rendered = format_caption_message(&meta);
        let total = utf16_len(&rendered.text);
        assert!(total <= MAX_CAPTION_UTF16);
        assert!(rendered.text.starts_with("..."));
        assert!(rendered.text.contains("report.pdf"));
        for entity in &rendered.entities {
            let (off, len) = match entity {
                tl::enums::MessageEntity::Bold(e) => (e.offset, e.length),
                tl::enums::MessageEntity::Code(e) => (e.offset, e.length),
                tl::enums::MessageEntity::Italic(e) => (e.offset, e.length),
                _ => (0, 0),
            };
            assert!(off >= 0 && len > 0 && (off as usize + len as usize) <= total);
        }
        let parsed = parse_caption(&rendered.text);
        assert!(parsed.is_some());
        if let Some(p) = parsed {
            assert_eq!(p.size, 4096);
            assert_eq!(p.part, 1);
            assert_eq!(p.parts, 2);
            assert_eq!(p.part_size, 2048);
        }
    }
}
