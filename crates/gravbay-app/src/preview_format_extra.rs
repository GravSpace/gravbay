//! Extra pure preview formatters: ZIP central directory listing, CSV/TSV table, and unified diff (`N3`, `N8`).

use gravbay_core::entry::format_bytes;

const MAX_ZIP_ENTRIES: usize = 500;
const MAX_TABLE_ROWS: usize = 200;
const MAX_TABLE_COLS: usize = 16;
const MAX_CELL_CHARS: usize = 28;
const MAX_DIFF_LINES: usize = 400;

/// Parse a ZIP archive's End-of-Central-Directory and Central Directory headers (zero new deps).
pub(crate) fn format_zip_listing(archive_name: &str, bytes: &[u8]) -> Result<String, &'static str> {
    let eocd_pos = find_eocd(bytes).ok_or("Could not find ZIP central directory.")?;
    let total_entries = read_u16(bytes, eocd_pos + 10) as usize;
    let cd_offset = read_u32(bytes, eocd_pos + 16) as usize;
    if cd_offset >= bytes.len() && total_entries > 0 {
        return Err("ZIP64 or truncated central directory is not supported inline.");
    }

    let mut pos = cd_offset;
    let mut lines = Vec::new();
    let mut total_uncompressed: u64 = 0;
    let mut total_compressed: u64 = 0;
    let mut truncated = false;

    for _ in 0..total_entries {
        if lines.len() >= MAX_ZIP_ENTRIES {
            truncated = true;
            break;
        }
        if pos + 46 > bytes.len() || &bytes[pos..pos + 4] != b"PK\x01\x02" {
            break;
        }
        let comp_size = u64::from(read_u32(bytes, pos + 20));
        let uncomp_size = u64::from(read_u32(bytes, pos + 24));
        let name_len = read_u16(bytes, pos + 28) as usize;
        let extra_len = read_u16(bytes, pos + 30) as usize;
        let comment_len = read_u16(bytes, pos + 32) as usize;
        let name_start = pos + 46;
        let name_end = name_start.saturating_add(name_len);
        if name_end > bytes.len() {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[name_start..name_end]);
        let is_dir = name.ends_with('/');
        let kind = if is_dir { "dir " } else { "file" };
        if !is_dir {
            total_uncompressed = total_uncompressed.saturating_add(uncomp_size);
            total_compressed = total_compressed.saturating_add(comp_size);
        }
        let ratio = if !is_dir && uncomp_size > 0 {
            let saved = uncomp_size.saturating_sub(comp_size) * 100 / uncomp_size;
            format!("{saved:>2}%")
        } else {
            "  -".to_string()
        };
        lines.push(format!(
            "  [{kind}] {:>10}  ({ratio})  {name}",
            format_bytes(uncomp_size)
        ));
        pos = name_end
            .saturating_add(extra_len)
            .saturating_add(comment_len);
    }

    let mut out = format!(
        "ZIP Archive: {archive_name}\nEntries: {}  |  Uncompressed: {}  |  Compressed: {}\n\n",
        total_entries,
        format_bytes(total_uncompressed),
        format_bytes(total_compressed)
    );
    out.push_str(&lines.join("\n"));
    if truncated {
        out.push_str(&format!("\n  … truncated after {MAX_ZIP_ENTRIES} entries"));
    }
    Ok(out)
}

/// Format CSV or TSV content into an aligned plain-text table (max 200 rows × 16 columns).
pub(crate) fn format_delimited_table(raw: &str, delimiter: char) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut total_rows = 0_usize;
    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        total_rows += 1;
        if rows.len() < MAX_TABLE_ROWS {
            rows.push(parse_delimited_row(line, delimiter));
        }
    }
    if rows.is_empty() {
        return "(empty table)".to_string();
    }
    let col_count = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .min(MAX_TABLE_COLS);
    let mut widths = vec![3_usize; col_count];
    for row in &rows {
        for (i, cell) in row.iter().take(col_count).enumerate() {
            widths[i] = widths[i].max(cell.chars().count().min(MAX_CELL_CHARS));
        }
    }

    let mut out = String::new();
    for (r_idx, row) in rows.iter().enumerate() {
        for (c_idx, w) in widths.iter().enumerate() {
            let cell = row.get(c_idx).map(String::as_str).unwrap_or("");
            let clipped = clip_cell(cell, MAX_CELL_CHARS);
            if c_idx > 0 {
                out.push_str(" │ ");
            }
            out.push_str(&format!("{clipped:<width$}", width = *w));
        }
        out.push('\n');
        if r_idx == 0 && rows.len() > 1 {
            for (c_idx, w) in widths.iter().enumerate() {
                if c_idx > 0 {
                    out.push_str("─┼─");
                }
                out.push_str(&"─".repeat(*w));
            }
            out.push('\n');
        }
    }
    if total_rows > MAX_TABLE_ROWS {
        out.push_str(&format!("\n… showing first {MAX_TABLE_ROWS} of {total_rows} rows\n"));
    }
    out
}

/// Produce a compact line-by-line unified diff between `left` (local) and `right` (remote).
pub(crate) fn format_unified_diff(
    left_label: &str,
    left: &str,
    right_label: &str,
    right: &str,
) -> String {
    let a: Vec<&str> = left.lines().collect();
    let b: Vec<&str> = right.lines().collect();
    let mut out = format!("--- {left_label}\n+++ {right_label}\n");
    let max_len = a.len().max(b.len());
    let mut shown = 0_usize;
    let mut changes = 0_usize;

    for i in 0..max_len {
        match (a.get(i), b.get(i)) {
            (Some(la), Some(rb)) if la == rb => {}
            (Some(la), Some(rb)) => {
                changes += 1;
                if shown < MAX_DIFF_LINES {
                    out.push_str(&format!("@@ line {} @@\n-{la}\n+{rb}\n", i + 1));
                    shown += 2;
                }
            }
            (Some(la), None) => {
                changes += 1;
                if shown < MAX_DIFF_LINES {
                    out.push_str(&format!("@@ line {} @@\n-{la}\n", i + 1));
                    shown += 1;
                }
            }
            (None, Some(rb)) => {
                changes += 1;
                if shown < MAX_DIFF_LINES {
                    out.push_str(&format!("@@ line {} @@\n+{rb}\n", i + 1));
                    shown += 1;
                }
            }
            (None, None) => {}
        }
    }

    if changes == 0 {
        out.push_str("(files are identical)\n");
    } else if shown >= MAX_DIFF_LINES {
        out.push_str(&format!("… diff truncated ({changes} differing lines total)\n"));
    }
    out
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let min_start = bytes.len().saturating_sub(65_557);
    let mut pos = bytes.len() - 22;
    loop {
        if &bytes[pos..pos + 4] == b"PK\x05\x06" {
            return Some(pos);
        }
        if pos <= min_start {
            return None;
        }
        pos -= 1;
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    let b0 = *bytes.get(offset).unwrap_or(&0);
    let b1 = *bytes.get(offset + 1).unwrap_or(&0);
    u16::from_le_bytes([b0, b1])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    let b0 = *bytes.get(offset).unwrap_or(&0);
    let b1 = *bytes.get(offset + 1).unwrap_or(&0);
    let b2 = *bytes.get(offset + 2).unwrap_or(&0);
    let b3 = *bytes.get(offset + 3).unwrap_or(&0);
    u32::from_le_bytes([b0, b1, b2, b3])
}

fn parse_delimited_row(line: &str, delim: char) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                let _ = chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == delim && !in_quotes {
            cols.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cols.push(cur.trim().to_string());
    cols
}

fn clip_cell(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_csv_table_with_quotes() {
        let csv = "name,role,note\n\"Ada, L.\",eng,ok\nBob,ops,fine\n";
        let out = format_delimited_table(csv, ',');
        assert!(out.contains("Ada, L."));
        assert!(out.contains("─┼─"));
        assert!(out.contains("Bob"));
    }

    #[test]
    fn formats_unified_diff_lines() {
        let diff = format_unified_diff("local.txt", "a\nb\nc\n", "remote.txt", "a\nB\nc\nd\n");
        assert!(diff.contains("-b\n+B"));
        assert!(diff.contains("+d"));
    }

    #[test]
    fn parses_minimal_zip_central_directory() {
        let mut buf = Vec::new();
        let cd_offset = 0_u32;
        let name = b"hello.txt";
        // Central directory file header
        buf.extend_from_slice(b"PK\x01\x02");
        buf.extend_from_slice(&[0; 16]);
        buf.extend_from_slice(&5_u32.to_le_bytes()); // comp
        buf.extend_from_slice(&10_u32.to_le_bytes()); // uncomp
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&[0; 16]); // extra/comment/disk/attrs/offset
        buf.extend_from_slice(name);
        // EOCD
        buf.extend_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&[0; 6]);
        buf.extend_from_slice(&1_u16.to_le_bytes()); // entries on disk
        buf.extend_from_slice(&1_u16.to_le_bytes()); // total entries
        buf.extend_from_slice(&((buf.len() - 10) as u32).to_le_bytes()); // cd size
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0_u16.to_le_bytes()); // comment len

        let out = format_zip_listing("test.zip", &buf).expect("parse zip");
        assert!(out.contains("hello.txt"));
        assert!(out.contains("50%"));
        assert!(out.contains("Entries: 1"));
    }
}
