//! Core traits, path/entry types, configuration, and security helpers for Gravbay.

#![deny(missing_docs)]

pub mod bookmark;
pub mod bookmark_import;
pub mod config;
pub mod credentials;
pub mod entry;
pub mod error;
pub mod fs;
pub mod host_key;
pub mod path;
pub mod pool;
pub mod pool_share_key;
pub mod share_key;
pub mod ssh_config;

pub use bookmark::{
    AuthMethod, Bookmark, BookmarkGroup, ProtocolKind, TelegramFormat, TelegramTarget,
};
pub use bookmark_import::{parse_rclone_conf, parse_winscp_ini, slugify};
pub use config::{AppConfig, ConflictRule, RowDensity, ThemeMode};
pub use credentials::{CredentialStore, MemoryCredentialStore, SecretString};
pub use entry::{EntryKind, Permissions, RemoteEntry};
pub use error::{CoreError, CoreResult};
pub use fs::{
    FsCapabilities, MemberRole, MultipartResumeState, RemoteAccessSnapshot, RemoteAccessSummary,
    RemoteFs, RemoteInviteLink, RemoteMember, RemoteReader, RemoteWriter, StorageQuota,
    UploadPartRecord,
};
pub use host_key::{format_sha256_fingerprint, HostKeyStatus, HostKeyStore};
pub use path::RemotePath;
pub use pool::{
    PoolEncryptionMode, PoolEncryptionSettings, PoolMemberConfig, PoolMemberQuota,
    PoolQuotaSummary, RoutingPolicy, StoragePool, POOL_GROUP_KEYCHAIN_KEY,
};
pub use pool_share_key::{PoolShareBundle, POOL_SHARE_BUNDLE_PREFIX};
pub use share_key::{TelegramShareBundle, GRAVSPACE_SHARE_BUNDLE_PREFIX, SHARE_BUNDLE_PREFIX};
pub use ssh_config::{parse_ssh_config, SshHostEntry};
