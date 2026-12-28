//! Pure formatters and archive listing helpers for expanded in-app preview (`F6`).

use std::io::Read;

use flate2::read::GzDecoder;
use gravbay_core::entry::format_bytes;

const MAX_ARCHIVE_ENTRIES: usize = 500;
const MAX_GZ_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TAR_SCAN_BYTES: u64 = 64 * 1024 * 1024;

/// Format JSON text with 2-space indentation.
pub(crate) fn format_json_pretty(raw: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    serde_json::to_string_pretty(&val).ok()
}

/// Format TOML text cleanly using canonical TOML serialization.
pub(crate) fn format_toml_pretty(raw: &str) -> Option<String> {
    let val: toml::Value = toml::from_str(raw).ok()?;
    toml::to_string_pretty(&val).ok()
}

/// Return a readable plain-text rendering of a Markdown document (zero extra deps).
pub(crate) fn format_markdown_outline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 64);
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.push_str(&format!("   ▸ {rest}\n"));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            out.push_str(&format!("\n  ■ {rest}\n"));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            out.push_str(&format!("\n━━ {rest} ━━\n"));
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            out.push_str(&format!("  • {rest}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Decode a `.tar`, `.tar.gz`, `.tgz`, `.gz`, or `.zip` payload into a readable preview buffer.
pub(crate) fn preview_archive_bytes(file_name: &str, bytes: &[u8]) -> Result<String, &'static str> {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        crate::preview_format_extra::format_zip_listing(file_name, bytes)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let decoder = GzDecoder::new(bytes).take(MAX_TAR_SCAN_BYTES);
        format_tar_stream(file_name, decoder)
    } else if lower.ends_with(".tar") {
        Ok(format_tar_listing(file_name, bytes))
    } else if lower.ends_with(".gz") {
        let mut decoder = GzDecoder::new(bytes);
        let mut text_bytes = Vec::new();
        decoder
            .by_ref()
            .take(MAX_GZ_TEXT_BYTES)
            .read_to_end(&mut text_bytes)
            .map_err(|_| "Could not decompress gzip file.")?;
        if crate::state::preview::is_probably_text(&text_bytes) {
            Ok(String::from_utf8_lossy(&text_bytes).into_owned())
        } else {
            Ok(format!(
                "Gzip file: {file_name}\nDecompressed size: {} (binary payload)",
                format_bytes(text_bytes.len() as u64)
            ))
        }
    } else {
        Err("Archive format is not supported for inline listing.")
    }
}

/// Parse POSIX ustar TAR headers directly from a byte slice.
pub(crate) fn format_tar_listing(archive_name: &str, tar_bytes: &[u8]) -> String {
    format_tar_stream(archive_name, tar_bytes).unwrap_or_else(|_| {
        format!("Archive: {archive_name}\n(could not read archive headers)\n")
    })
}

/// Stream POSIX ustar TAR headers using fixed stack buffers (no full-archive RAM copy).
fn format_tar_stream(archive_name: &str, mut reader: impl Read) -> Result<String, &'static str> {
    let mut lines = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut truncated = false;
    let mut header = [0_u8; 512];
    let mut skip_buf = [0_u8; 8192];

    loop {
        if !read_header_block(&mut reader, &mut header)? {
            break;
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }
        if lines.len() >= MAX_ARCHIVE_ENTRIES {
            truncated = true;
            break;
        }
        let name = read_c_str(&header[0..100]);
        let prefix = read_c_str(&header[345..500]);
        let full_name = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let size = parse_octal(&header[124..136]);
        let typeflag = header[156];
        let kind = if typeflag == b'5' || full_name.ends_with('/') {
            "dir "
        } else {
            total_bytes = total_bytes.saturating_add(size);
            "file"
        };
        lines.push(format!("  [{kind}] {:>10}  {full_name}", format_bytes(size)));

        let skip_bytes = size.div_ceil(512).saturating_mul(512);
        if !skip_exact_bytes(&mut reader, skip_bytes, &mut skip_buf)? {
            break;
        }
    }

    let mut out = format!(
        "Archive: {archive_name}\nEntries: {}{} · Uncompressed: {}\n\n",
        lines.len(),
        if truncated { "+" } else { "" },
        format_bytes(total_bytes)
    );
    if lines.is_empty() {
        out.push_str("(empty archive)\n");
    } else {
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
        if truncated {
            out.push_str("\n… truncated at 500 entries\n");
        }
    }
    Ok(out)
}

fn read_header_block(reader: &mut impl Read, buf: &mut [u8; 512]) -> Result<bool, &'static str> {
    let mut filled = 0_usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => return Ok(false),
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("Could not decompress gzip archive."),
        }
    }
    Ok(true)
}

fn skip_exact_bytes(
    reader: &mut impl Read,
    mut remaining: u64,
    scratch: &mut [u8; 8192],
) -> Result<bool, &'static str> {
    while remaining > 0 {
        let want = (remaining as usize).min(scratch.len());
        match reader.read(&mut scratch[..want]) {
            Ok(0) => return Ok(false),
            Ok(n) => remaining -= n as u64,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("Could not decompress gzip archive."),
        }
    }
    Ok(true)
}

fn read_c_str(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

fn parse_octal(buf: &[u8]) -> u64 {
    let s = read_c_str(buf);
    u64::from_str_radix(s.trim(), 8).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn formats_json_toml_and_markdown() {
        let j = format_json_pretty(r#"{"a":1,"b":[2]}"#).expect("json");
        assert!(j.contains("\n  \"a\": 1"));

        let t = format_toml_pretty("name=\"gravbay\"\nport=22\n").expect("toml");
        assert!(t.contains("name = \"gravbay\""));

        let m = format_markdown_outline("# Title\n- item\n");
        assert!(m.contains("━━ Title ━━"));
        assert!(m.contains("• item"));
    }

    #[test]
    fn lists_tar_gz_entries() {
        let mut tar = vec![0_u8; 512];
        let name = b"hello.txt";
        tar[..name.len()].copy_from_slice(name);
        let size_oct = b"00000000005\0";
        tar[124..136].copy_from_slice(size_oct);
        tar[156] = b'0';
        tar.extend_from_slice(b"world");
        tar.resize(tar.len() + (512 - 5), 0);
        tar.resize(tar.len() + 1024, 0);

        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&tar).expect("gz write");
        let compressed = gz.finish().expect("gz finish");

        let listing = preview_archive_bytes("bundle.tar.gz", &compressed).expect("listing");
        assert!(listing.contains("hello.txt"));
        assert!(listing.contains("5 B"));
    }

    #[test]
    fn truncates_tar_stream_at_entry_limit() {
        let mut tar = Vec::with_capacity(512 * 505);
        for i in 0..502_u32 {
            let mut hdr = [0_u8; 512];
            let name = format!("f{i}.txt");
            hdr[..name.len()].copy_from_slice(name.as_bytes());
            hdr[124..136].copy_from_slice(b"00000000000\0");
            hdr[156] = b'0';
            tar.extend_from_slice(&hdr);
        }
        let listing = format_tar_listing("many.tar", &tar);
        assert!(listing.contains("Entries: 500+"));
        assert!(listing.contains("truncated at 500 entries"));
    }
}
