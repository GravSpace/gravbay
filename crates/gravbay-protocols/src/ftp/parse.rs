//! FTP `MLSD` (RFC 3659) and Unix `LIST` directory entry parsers.

use chrono::{DateTime, NaiveDateTime, Utc};
use gravbay_core::{EntryKind, Permissions, RemoteEntry, RemotePath};

/// Parse one line from an FTP `MLSD` response into a [`RemoteEntry`].
pub fn parse_mlsd_line(parent: &RemotePath, line: &str) -> Option<RemoteEntry> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let (facts_raw, name_raw) = trimmed.split_once(' ')?;
    let name = name_raw.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }

    let mut kind = EntryKind::File;
    let mut size = None;
    let mut modified = None;
    let mut mode = None;

    for fact in facts_raw.split(';').filter(|s| !s.is_empty()) {
        let Some((key, val)) = fact.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "type" => match val.to_ascii_lowercase().as_str() {
                "dir" => kind = EntryKind::Directory,
                "cdir" | "pdir" => return None,
                "os.unix=symlink" | "symlink" => kind = EntryKind::Symlink,
                _ => kind = EntryKind::File,
            },
            "size" => size = val.parse::<u64>().ok(),
            "modify" => modified = parse_mlsd_time(val),
            "unix.mode" => mode = Permissions::parse_octal(val),
            _ => {}
        }
    }

    let path = parent.join(name).ok()?;
    Some(RemoteEntry {
        path,
        name: name.to_string(),
        kind,
        size: (kind != EntryKind::Directory).then_some(size).flatten(),
        modified,
        permissions: mode,
        owner: None,
    })
}

/// Parse one line from a Unix-style FTP `LIST` response into a [`RemoteEntry`].
pub fn parse_list_line(parent: &RemotePath, line: &str) -> Option<RemoteEntry> {
    let trimmed = line.trim_end_matches(['\r', '\n']).trim();
    if trimmed.is_empty() || trimmed.starts_with("total ") {
        return None;
    }

    // Standard Unix `ls -l`: perms links owner group size mon day time/year name...
    let mut parts = trimmed.split_whitespace();
    let perms_str = parts.next()?;
    if perms_str.len() < 10 {
        return None;
    }
    let kind = match perms_str.as_bytes()[0] {
        b'd' => EntryKind::Directory,
        b'l' => EntryKind::Symlink,
        b'-' => EntryKind::File,
        _ => return None,
    };
    let permissions = parse_symbolic_mode(&perms_str[1..10]);
    let _links = parts.next()?;
    let owner = parts.next()?.to_string();
    let _group = parts.next()?;
    let size = parts.next()?.parse::<u64>().ok();
    let _month = parts.next()?;
    let _day = parts.next()?;
    let _time_or_year = parts.next()?;

    let rest = parts.collect::<Vec<_>>().join(" ");
    let name = if kind == EntryKind::Symlink {
        rest.split(" -> ").next().unwrap_or(&rest).trim()
    } else {
        rest.trim()
    };
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }

    let path = parent.join(name).ok()?;
    Some(RemoteEntry {
        path,
        name: name.to_string(),
        kind,
        size: (kind != EntryKind::Directory).then_some(size).flatten(),
        modified: None,
        permissions: Some(permissions),
        owner: Some(owner),
    })
}

/// Parse an RFC 3659 `YYYYMMDDHHMMSS[.sss]` timestamp into UTC.
pub fn parse_mlsd_time(raw: &str) -> Option<DateTime<Utc>> {
    let core = raw.split('.').next()?;
    if core.len() < 14 {
        return None;
    }
    NaiveDateTime::parse_from_str(&core[..14], "%Y%m%d%H%M%S")
        .ok()
        .map(|dt| dt.and_utc())
}

fn parse_symbolic_mode(rwx: &str) -> Permissions {
    let bytes = rwx.as_bytes();
    let mut mode = 0_u32;
    for (idx, bit) in [
        (0, 0o400),
        (1, 0o200),
        (2, 0o100),
        (3, 0o040),
        (4, 0o020),
        (5, 0o010),
        (6, 0o004),
        (7, 0o002),
        (8, 0o001),
    ] {
        if let Some(&ch) = bytes.get(idx) {
            if ch != b'-' {
                mode |= bit;
            }
        }
    }
    Permissions(mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mlsd_entries_and_skips_dot_dirs() {
        let root = RemotePath::root();
        let file = parse_mlsd_line(
            &root,
            "type=file;size=4096;modify=20261224053015;UNIX.mode=0644; report.pdf",
        )
        .expect("file entry");
        assert_eq!(file.name, "report.pdf");
        assert_eq!(file.kind, EntryKind::File);
        assert_eq!(file.size, Some(4096));
        assert_eq!(file.permissions, Some(Permissions(0o644)));
        assert!(file.modified.is_some());

        let dir = parse_mlsd_line(&root, "type=dir;modify=20261224053015; backups").expect("dir");
        assert_eq!(dir.kind, EntryKind::Directory);
        assert_eq!(dir.size, None);

        assert!(parse_mlsd_line(&root, "type=cdir; .").is_none());
        assert!(parse_mlsd_line(&root, "type=pdir; ..").is_none());
    }

    #[test]
    fn parses_unix_list_lines() {
        let root = RemotePath::parse("/pub").expect("valid");
        let file = parse_list_line(
            &root,
            "-rw-r--r-- 1 gravbay gravbay 12345 Dec 24 05:30 archive.tar.gz",
        )
        .expect("list file");
        assert_eq!(file.path.as_str(), "/pub/archive.tar.gz");
        assert_eq!(file.size, Some(12345));
        assert_eq!(file.permissions, Some(Permissions(0o644)));
        assert_eq!(file.owner.as_deref(), Some("gravbay"));

        let link = parse_list_line(
            &root,
            "lrwxrwxrwx 1 root root 11 Dec 24 05:30 latest -> release-v1",
        )
        .expect("symlink");
        assert_eq!(link.kind, EntryKind::Symlink);
        assert_eq!(link.name, "latest");

        assert!(parse_list_line(&root, "total 16").is_none());
    }
}
