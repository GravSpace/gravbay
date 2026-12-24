//! Core traits, path/entry types, configuration, and security helpers for Gravbay.

#![deny(missing_docs)]

pub mod bookmark;
pub mod config;
pub mod credentials;
pub mod entry;
pub mod error;
pub mod fs;
pub mod host_key;
pub mod path;
pub mod ssh_config;

pub use bookmark::{AuthMethod, Bookmark, BookmarkGroup, ProtocolKind};
pub use config::{AppConfig, ConflictRule, RowDensity, ThemeMode};
pub use credentials::{CredentialStore, MemoryCredentialStore, SecretString};
pub use entry::{EntryKind, Permissions, RemoteEntry};
pub use error::{CoreError, CoreResult};
pub use fs::{
    FsCapabilities, MultipartResumeState, RemoteFs, RemoteReader, RemoteWriter, UploadPartRecord,
};
pub use host_key::{format_sha256_fingerprint, HostKeyStatus, HostKeyStore};
pub use path::RemotePath;
pub use ssh_config::{parse_ssh_config, SshHostEntry};
