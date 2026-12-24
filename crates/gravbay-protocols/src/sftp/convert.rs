//! Conversions between `russh-sftp` metadata and `gravbay-core` types.

use chrono::{DateTime, Utc};
use gravbay_core::{EntryKind, Permissions, RemoteEntry, RemotePath};
use russh_sftp::protocol::{FileAttributes, FileType};

/// Convert an SFTP directory entry into a [`RemoteEntry`].
#[must_use]
pub fn to_remote_entry(path: RemotePath, name: String, attrs: &FileAttributes) -> RemoteEntry {
    let kind = match attrs.file_type() {
        FileType::Dir => EntryKind::Directory,
        FileType::Symlink => EntryKind::Symlink,
        _ => EntryKind::File,
    };
    let modified = attrs
        .mtime
        .and_then(|secs| DateTime::<Utc>::from_timestamp(i64::from(secs), 0));
    let permissions = attrs.permissions.map(Permissions);
    let owner = attrs
        .user
        .clone()
        .or_else(|| attrs.uid.map(|uid| uid.to_string()));

    RemoteEntry {
        path,
        name,
        kind,
        size: attrs.size,
        modified,
        permissions,
        owner,
    }
}
