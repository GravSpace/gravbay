//! Directory entry and POSIX permission models.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::RemotePath;

/// Type of a remote filesystem object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntryKind {
    /// Regular file.
    File,
    /// Directory or bucket prefix.
    Directory,
    /// Symbolic link.
    Symlink,
}

/// POSIX file mode bits (e.g., `0o755`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Permissions(pub u32);

impl Permissions {
    /// Format mode as a 10-character ls-style string (`drwxr-xr-x`).
    #[must_use]
    pub fn format_symbolic(self, kind: EntryKind) -> String {
        let prefix = match kind {
            EntryKind::Directory => 'd',
            EntryKind::Symlink => 'l',
            EntryKind::File => '-',
        };
        let bits = self.0 & 0o777;
        let mut out = String::with_capacity(10);
        out.push(prefix);
        for shift in [6, 3, 0] {
            let triad = (bits >> shift) & 0b111;
            out.push(if triad & 0b100 != 0 { 'r' } else { '-' });
            out.push(if triad & 0b010 != 0 { 'w' } else { '-' });
            out.push(if triad & 0b001 != 0 { 'x' } else { '-' });
        }
        out
    }

    /// Format octal mode string (`0755`).
    #[must_use]
    pub fn format_octal(self) -> String {
        format!("{:04o}", self.0 & 0o7777)
    }

    /// Parse an octal permission string such as `"755"` or `"0644"`.
    #[must_use]
    pub fn parse_octal(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 4 {
            return None;
        }
        u32::from_str_radix(trimmed, 8).ok().map(Self)
    }
}

/// Metadata for one entry returned by a remote filesystem listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    /// Full normalized remote path.
    pub path: RemotePath,
    /// Display basename.
    pub name: String,
    /// Entry type.
    pub kind: EntryKind,
    /// Size in bytes (`None` for unknown or directories where omitted).
    pub size: Option<u64>,
    /// Last modification time in UTC.
    pub modified: Option<DateTime<Utc>>,
    /// POSIX permissions when supported by the protocol.
    pub permissions: Option<Permissions>,
    /// Owner display name or numeric UID.
    pub owner: Option<String>,
}

impl RemoteEntry {
    /// Returns `true` if this entry is a directory.
    #[must_use]
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Directory
    }

    /// Returns `true` if this entry is hidden (starts with `.`).
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }
}

/// Format byte sizes in compact human-readable form (e.g., `4.2 KB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut idx = 0;
    while value >= 1024.0 && idx < UNITS.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[idx])
    }
}

#[cfg(test)]
mod tests {
    use super::{format_bytes, EntryKind, Permissions};

    #[test]
    fn formats_and_parses_permissions() {
        let perm = Permissions::parse_octal("755").expect("valid octal");
        assert_eq!(perm.format_octal(), "0755");
        assert_eq!(perm.format_symbolic(EntryKind::Directory), "drwxr-xr-x");
        assert_eq!(
            Permissions(0o644).format_symbolic(EntryKind::File),
            "-rw-r--r--"
        );
        assert!(Permissions::parse_octal("999").is_none());
    }

    #[test]
    fn formats_byte_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(4300), "4.2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }
}
