//! Editable state model for POSIX `chmod` permissions and S3/MinIO canned object ACLs.

use gravbay_core::{EntryKind, Permissions, RemoteEntry, RemotePath};

/// Mode editor variant matching the connected backend's capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionKind {
    /// POSIX octal + r/w/x matrix (`SFTP`, `FTP`, `FTPS`).
    Posix { mode: u32, raw_octal: String },
    /// S3/MinIO canned object ACL (`private`, `public-read`, etc.).
    S3Acl { acl: String, loading: bool },
}

/// Self-contained draft for the Edit Permissions / Object ACL modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChmodDraft {
    pub path: RemotePath,
    pub name: String,
    pub entry_kind: EntryKind,
    pub parent: RemotePath,
    pub kind: PermissionKind,
}

impl ChmodDraft {
    /// Build a POSIX chmod draft from a remote entry.
    pub fn posix(entry: &RemoteEntry) -> Self {
        let default_mode = if entry.is_dir() { 0o755 } else { 0o644 };
        let mode = entry
            .permissions
            .map(|p| p.0 & 0o7777)
            .unwrap_or(default_mode);
        Self {
            parent: entry.path.parent().unwrap_or_else(RemotePath::root),
            path: entry.path.clone(),
            name: entry.name.clone(),
            entry_kind: entry.kind,
            kind: PermissionKind::Posix {
                mode,
                raw_octal: format!("{mode:04o}"),
            },
        }
    }

    /// Build an S3/MinIO object ACL draft.
    pub fn s3_acl(entry: &RemoteEntry) -> Self {
        Self {
            parent: entry.path.parent().unwrap_or_else(RemotePath::root),
            path: entry.path.clone(),
            name: entry.name.clone(),
            entry_kind: entry.kind,
            kind: PermissionKind::S3Acl {
                acl: "private".to_string(),
                loading: true,
            },
        }
    }

    /// Toggle one POSIX permission bit (e.g. `0o400`) and keep octal text in sync.
    pub fn toggle_bit(&mut self, mask: u32) -> Option<String> {
        if let PermissionKind::Posix { mode, raw_octal } = &mut self.kind {
            *mode ^= mask;
            *raw_octal = format!("{:04o}", *mode & 0o7777);
            return Some(raw_octal.clone());
        }
        None
    }

    /// Update raw octal text and sync mode bits when valid.
    pub fn set_octal(&mut self, raw: String) {
        if let PermissionKind::Posix { mode, raw_octal } = &mut self.kind {
            if let Some(parsed) = Permissions::parse_octal(&raw) {
                *mode = parsed.0 & 0o7777;
            }
            *raw_octal = raw;
        }
    }

    /// Return `true` when the draft can be submitted.
    pub fn is_valid(&self) -> bool {
        match &self.kind {
            PermissionKind::Posix { raw_octal, .. } => {
                Permissions::parse_octal(raw_octal).is_some()
            }
            PermissionKind::S3Acl { acl, .. } => !acl.trim().is_empty(),
        }
    }

    /// Return the current POSIX symbolic preview string (`-rwxr-xr-x`).
    pub fn symbolic(&self) -> Option<String> {
        match &self.kind {
            PermissionKind::Posix { mode, raw_octal } => {
                let perms = Permissions::parse_octal(raw_octal).unwrap_or(Permissions(*mode));
                Some(perms.format_symbolic(self.entry_kind))
            }
            PermissionKind::S3Acl { .. } => None,
        }
    }
}

/// Canned S3/MinIO object ACL options presented in the modal.
pub const S3_ACL_OPTIONS: &[(&str, &str)] = &[
    ("private", "Private — owner only"),
    ("public-read", "Public read — anyone can download"),
    ("public-read-write", "Public read/write — anyone can modify"),
    (
        "authenticated-read",
        "Authenticated read — signed-in accounts",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_file() -> RemoteEntry {
        RemoteEntry {
            path: RemotePath::parse("/app/run.sh").expect("path"),
            name: "run.sh".to_string(),
            kind: EntryKind::File,
            size: Some(128),
            modified: None,
            permissions: Some(Permissions(0o644)),
            owner: None,
        }
    }

    #[test]
    fn syncs_bits_and_octal_bidirectionally() {
        let mut draft = ChmodDraft::posix(&sample_file());
        assert_eq!(draft.symbolic().as_deref(), Some("-rw-r--r--"));
        assert!(draft.is_valid());

        let updated = draft.toggle_bit(0o111).expect("posix");
        assert_eq!(updated, "0755");
        assert_eq!(draft.symbolic().as_deref(), Some("-rwxr-xr-x"));

        draft.set_octal("600".to_string());
        assert_eq!(draft.symbolic().as_deref(), Some("-rw-------"));

        draft.set_octal("999".to_string());
        assert!(!draft.is_valid());
    }

    #[test]
    fn uses_entry_parent_for_nested_paths() {
        let draft = ChmodDraft::s3_acl(&sample_file());
        assert_eq!(draft.parent.as_str(), "/app");
        assert!(draft.is_valid());
    }
}
