//! WebDAV `PROPFIND` XML parser and URL path percent-encoding helpers.

use chrono::{DateTime, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};
use quick_xml::events::Event;
use quick_xml::Reader;

/// Percent-encode a [`RemotePath`] segment-by-segment for HTTP URLs.
pub fn encode_path(path: &RemotePath) -> String {
    let raw = path.as_str();
    if raw == "/" {
        return "/".to_string();
    }
    let mut out = String::with_capacity(raw.len() + 8);
    for seg in raw.split('/').filter(|s| !s.is_empty()) {
        out.push('/');
        encode_segment_into(seg, &mut out);
    }
    out
}

/// Decode percent-encoded octets in a URL path segment or href.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a WebDAV `207 Multi-Status` XML body.
///
/// When `exclude_path` is `Some`, the matching collection itself is omitted
/// so `Depth: 1` listings return only direct children.
pub fn parse_multistatus(
    xml: &str,
    exclude_path: Option<&RemotePath>,
) -> CoreResult<Vec<RemoteEntry>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut entries = Vec::new();
    let mut current: Option<RawResponse> = None;
    let mut active_tag: Option<Tag> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"response" => current = Some(RawResponse::default()),
                    b"href" => active_tag = Some(Tag::Href),
                    b"collection" => {
                        if let Some(item) = current.as_mut() {
                            item.is_collection = true;
                        }
                    }
                    b"getcontentlength" => active_tag = Some(Tag::ContentLength),
                    b"getlastmodified" => active_tag = Some(Tag::LastModified),
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == b"collection" {
                    if let Some(item) = current.as_mut() {
                        item.is_collection = true;
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if let (Some(tag), Some(item)) = (active_tag, current.as_mut()) {
                    let raw = std::str::from_utf8(t.as_ref()).unwrap_or_default();
                    match tag {
                        Tag::Href => item.href.push_str(raw),
                        Tag::ContentLength => item.content_length = raw.trim().parse::<u64>().ok(),
                        Tag::LastModified => item.last_modified = parse_http_date(raw.trim()),
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = e.local_name();
                match local.as_ref() {
                    b"response" => {
                        if let Some(raw) = current.take() {
                            if let Some(entry) = raw.into_entry(exclude_path) {
                                entries.push(entry);
                            }
                        }
                    }
                    b"href" | b"getcontentlength" | b"getlastmodified" => active_tag = None,
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                return Err(CoreError::Connection {
                    message: format!("invalid WebDAV PROPFIND XML: {err}"),
                });
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(entries)
}

#[derive(Clone, Copy)]
enum Tag {
    Href,
    ContentLength,
    LastModified,
}

#[derive(Default)]
struct RawResponse {
    href: String,
    is_collection: bool,
    content_length: Option<u64>,
    last_modified: Option<DateTime<Utc>>,
}

impl RawResponse {
    fn into_entry(self, exclude_path: Option<&RemotePath>) -> Option<RemoteEntry> {
        let path_part = strip_origin(&self.href);
        let decoded = percent_decode(path_part);
        let normalized = decoded.trim_end_matches('/');
        let candidate = if normalized.is_empty() {
            RemotePath::root()
        } else {
            RemotePath::parse(normalized).ok()?
        };

        if exclude_path.is_some_and(|excl| excl == &candidate) {
            return None;
        }
        if candidate.as_str() == "/" && exclude_path.is_some() {
            return None;
        }

        let kind = if self.is_collection {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        Some(RemoteEntry {
            name: candidate.file_name().to_string(),
            path: candidate,
            kind,
            size: (kind == EntryKind::File)
                .then_some(self.content_length)
                .flatten(),
            modified: self.last_modified,
            permissions: None,
            owner: None,
        })
    }
}

fn strip_origin(href: &str) -> &str {
    if let Some(rest) = href
        .strip_prefix("http://")
        .or_else(|| href.strip_prefix("https://"))
    {
        rest.find('/').map_or("/", |idx| &rest[idx..])
    } else {
        href
    }
}

fn parse_http_date(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc2822(raw)
        .or_else(|_| DateTime::parse_from_rfc3339(raw))
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn encode_segment_into(seg: &str, out: &mut String) {
    for byte in seg.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_char(byte >> 4));
            out.push(hex_char(byte & 0x0F));
        }
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_char(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multistatus_and_skips_parent_collection() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <D:multistatus xmlns:D="DAV:">
          <D:response>
            <D:href>/docs/</D:href>
            <D:propstat><D:prop>
              <D:resourcetype><D:collection/></D:resourcetype>
            </D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/docs/my%20notes.md</D:href>
            <D:propstat><D:prop>
              <D:resourcetype/>
              <D:getcontentlength>2048</D:getcontentlength>
              <D:getlastmodified>Thu, 24 Dec 2026 05:30:00 GMT</D:getlastmodified>
            </D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>https://dav.example.com/docs/sub/</D:href>
            <D:propstat><D:prop>
              <D:resourcetype><D:collection/></D:resourcetype>
            </D:prop></D:propstat>
          </D:response>
        </D:multistatus>"#;

        let parent = RemotePath::parse("/docs").expect("valid");
        let entries = parse_multistatus(xml, Some(&parent)).expect("xml parses");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "my notes.md");
        assert_eq!(entries[0].size, Some(2048));
        assert!(entries[0].modified.is_some());
        assert_eq!(entries[1].name, "sub");
        assert_eq!(entries[1].kind, EntryKind::Directory);
    }

    #[test]
    fn encodes_and_decodes_paths() {
        let path = RemotePath::parse("/my folder/file #1.txt").expect("valid");
        let encoded = encode_path(&path);
        assert_eq!(encoded, "/my%20folder/file%20%231.txt");
        assert_eq!(percent_decode(&encoded), "/my folder/file #1.txt");
    }
}
