//! Bookmark and connection profile models (never store plaintext secrets).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Supported remote transfer protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProtocolKind {
    /// SSH File Transfer Protocol.
    Sftp,
    /// Plain FTP.
    Ftp,
    /// FTP over TLS.
    Ftps,
    /// WebDAV over HTTP/HTTPS.
    WebDav,
    /// Amazon S3 or S3-compatible storage (`aws-sdk-s3`).
    S3,
    /// Telegram MTProto personal cloud storage (private channel or Saved Messages).
    Telegram,
    /// Google Drive cloud storage via OAuth 2.0 PKCE + Drive API v3.
    GoogleDrive,
    /// Local filesystem directory (useful for Dual-Pane transfers and Storage Pools).
    Local,
}

impl ProtocolKind {
    /// Default TCP port for the protocol.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Sftp => 22,
            Self::Ftp | Self::Ftps => 21,
            Self::WebDav | Self::S3 | Self::Telegram | Self::GoogleDrive => 443,
            Self::Local => 0,
        }
    }

    /// Short uppercase label for badges and UI tables.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Sftp => "SFTP",
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::WebDav => "WebDAV",
            Self::S3 => "S3",
            Self::Telegram => "Telegram",
            Self::GoogleDrive => "Google Drive",
            Self::Local => "Local",
        }
    }
}

/// Storage destination for a Telegram Drive bookmark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelegramTarget {
    /// Dedicated private broadcast channel (`chat_id` or auto-created `"Gravbay Drive"`).
    #[default]
    Channel,
    /// Dedicated private megagroup/supergroup (supports non-admin member uploads).
    Supergroup,
    /// Logged-in user's Saved Messages chat (`PeerSelf`).
    SavedMessages,
}

/// Remote message & index format used by a Telegram Drive target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelegramFormat {
    /// Native Gravbay index (`gravbay_index.db.gz`, `gravbay:op:v1`, `gravbay:v1`, `GBE1`).
    #[default]
    Gravbay,
    /// Compatible reader (+ raw unmanaged uploads) for `storage-object` (`gravspace:*`, `GVTG`).
    Gravspace,
}

/// Authentication mechanism referenced by a bookmark.
///
/// Secrets (passwords, key passphrases, S3 secret keys) live exclusively
/// in the OS keychain and are referenced by `bookmark.id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthMethod {
    /// Username and password fetched from the OS keychain.
    Password,
    /// Private SSH key file (optional passphrase in OS keychain).
    SshKey {
        /// Path to the local private key file.
        key_path: PathBuf,
    },
    /// OS SSH agent (OpenSSH agent / macOS Keychain agent / Pageant).
    SshAgent,
    /// S3 access key ID (secret key in OS keychain).
    S3AccessKey {
        /// Public access key identifier.
        access_key_id: String,
    },
    /// Telegram MTProto user credentials (`api_hash` lives in OS keychain).
    Telegram {
        /// Telegram application `api_id` from `my.telegram.org`.
        api_id: i32,
        /// Target chat mode (`Channel` by default, or `SavedMessages`).
        #[serde(default)]
        target: TelegramTarget,
        /// Optional target channel ID (`None` auto-creates/uses private `"Gravbay Drive"` channel).
        #[serde(default)]
        chat_id: Option<i64>,
        /// Encrypt uploaded file payloads client-side (passphrase lives in OS keychain).
        #[serde(default)]
        encrypt_files: bool,
        /// Map top-level folders to native Telegram Forum Topics (Supergroup with Topics only).
        #[serde(default)]
        use_topics: bool,
        /// Message/index format (`Gravbay` by default, or `Gravspace` for `storage-object`).
        #[serde(default)]
        format: TelegramFormat,
        /// Optional local path to `storage-object`'s `telegram.db` (read-only) for `GVTG` decryption.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gravspace_db_path: Option<PathBuf>,
    },
    /// Google Drive OAuth 2.0 (optional client secret and refresh token live in OS keychain).
    GoogleDrive {
        /// OAuth 2.0 Client ID from Google Cloud Console.
        client_id: String,
        /// Drive root folder path synced by Gravbay (default `"gravbay"`; `"/"` opens My Drive root).
        #[serde(default = "default_gdrive_folder")]
        root_folder: String,
        /// Request full `drive` scope to read pre-existing folders created outside Gravbay.
        #[serde(default)]
        full_access: bool,
    },
}

fn default_gdrive_folder() -> String {
    "gravbay".to_string()
}

/// Saved server or cloud storage connection bookmark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    /// Stable identifier used as the OS keychain lookup key.
    pub id: String,
    /// Human-readable label shown in the sidebar.
    pub name: String,
    /// Optional group label for sidebar organization.
    pub group: Option<String>,
    /// Target protocol.
    pub protocol: ProtocolKind,
    /// Hostname, IP, or S3 endpoint host.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Remote username (unused for anonymous or some S3 configs).
    pub username: String,
    /// Optional initial remote directory or bucket prefix.
    pub initial_path: Option<String>,
    /// Authentication strategy.
    pub auth: AuthMethod,
    /// Optional S3 bucket name.
    #[serde(default)]
    pub bucket: Option<String>,
    /// Optional S3 region (e.g. `"us-east-1"`, `"auto"` for R2).
    #[serde(default)]
    pub region: Option<String>,
    /// Optional custom S3 endpoint URL (MinIO, R2, Wasabi, B2).
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Use S3 path-style addressing (needed by MinIO and some S3 clones).
    #[serde(default)]
    pub force_path_style: bool,
    /// Explicit TLS toggle (`None` uses protocol default: HTTPS/TLS on for FTPS/WebDAV/S3).
    #[serde(default)]
    pub use_tls: Option<bool>,
    /// Use implicit FTPS from byte 0 (also enabled automatically on port 990).
    #[serde(default)]
    pub implicit_tls: bool,
    /// User-pinned favorite remote folder paths for quick jumping (`N2`).
    #[serde(default)]
    pub pinned_paths: Vec<String>,
    /// Block mutating actions (write/upload/rename/delete/chmod) in the UI (`N11`).
    #[serde(default)]
    pub read_only: bool,
    /// Optional environment tag (`"prod"`, `"staging"`, `"dev"`) shown in the toolbar (`N11`).
    #[serde(default)]
    pub env_tag: Option<String>,
    /// Optional ID of another SSH bookmark used as a `ProxyJump` bastion host (`N10`).
    #[serde(default)]
    pub jump_bookmark_id: Option<String>,
    /// Encrypt uploaded file payloads client-side with `GBE1` (passphrase in OS keychain, `N12`).
    #[serde(default)]
    pub encrypt_files: bool,
}

impl Bookmark {
    /// Build a new bookmark using the protocol's default port.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        protocol: ProtocolKind,
        host: impl Into<String>,
        username: impl Into<String>,
        auth: AuthMethod,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            group: None,
            protocol,
            host: host.into(),
            port: protocol.default_port(),
            username: username.into(),
            initial_path: None,
            auth,
            bucket: None,
            region: None,
            endpoint: None,
            force_path_style: false,
            use_tls: None,
            implicit_tls: false,
            pinned_paths: Vec::new(),
            read_only: false,
            env_tag: None,
            jump_bookmark_id: None,
            encrypt_files: false,
        }
    }

    /// Whether TLS should be enabled for this bookmark based on explicit flag or default.
    #[must_use]
    pub const fn tls_enabled(&self) -> bool {
        match self.use_tls {
            Some(v) => v,
            None => matches!(
                self.protocol,
                ProtocolKind::Sftp
                    | ProtocolKind::Ftps
                    | ProtocolKind::WebDav
                    | ProtocolKind::S3
                    | ProtocolKind::Telegram
                    | ProtocolKind::GoogleDrive
            ),
        }
    }

    /// Stable keychain account identifier for this bookmark.
    #[must_use]
    pub fn keychain_key(&self) -> String {
        format!(
            "{}:{}",
            self.protocol.display_name().to_lowercase(),
            self.id
        )
    }

    /// Separate keychain identifier for Telegram Drive client-side encryption passphrase.
    #[must_use]
    pub fn encryption_keychain_key(&self) -> String {
        format!("{}:enc", self.keychain_key())
    }

    /// Separate keychain identifier for Google Drive OAuth client secret.
    #[must_use]
    pub fn google_client_secret_keychain_key(&self) -> String {
        format!("googledrive:{}:client_secret", self.id)
    }

    /// Separate keychain identifier for Google Drive OAuth refresh token.
    #[must_use]
    pub fn google_refresh_token_keychain_key(&self) -> String {
        format!("googledrive:{}:refresh_token", self.id)
    }
}

/// Named sidebar folder for grouping bookmarks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkGroup {
    /// Display name.
    pub name: String,
    /// Whether the group starts collapsed in the sidebar.
    pub collapsed: bool,
}

#[cfg(test)]
mod tests {
    use super::{AuthMethod, Bookmark, ProtocolKind, TelegramFormat, TelegramTarget};

    #[test]
    fn deserializes_legacy_bookmark_without_m4_fields() {
        let legacy = r#"
id = "prod"
name = "Production"
protocol = "sftp"
host = "prod.example"
port = 22
username = "deploy"

[auth]
type = "password"
"#;
        let bm: Bookmark = toml::from_str(legacy).expect("legacy bookmark parses");
        assert_eq!(bm.protocol, ProtocolKind::Sftp);
        assert_eq!(bm.auth, AuthMethod::Password);
        assert!(bm.bucket.is_none());
        assert!(!bm.force_path_style);
        assert!(bm.tls_enabled());
        assert!(!bm.implicit_tls);
    }

    #[test]
    fn webdav_and_ftp_tls_defaults() {
        let dav = Bookmark::new(
            "d1",
            "Nextcloud",
            ProtocolKind::WebDav,
            "cloud.local",
            "u",
            AuthMethod::Password,
        );
        assert!(dav.tls_enabled());
        let ftp = Bookmark::new(
            "f1",
            "Archive",
            ProtocolKind::Ftp,
            "ftp.local",
            "u",
            AuthMethod::Password,
        );
        assert!(!ftp.tls_enabled());
        let ftps = Bookmark::new(
            "f2",
            "Secure",
            ProtocolKind::Ftps,
            "ftp.local",
            "u",
            AuthMethod::Password,
        );
        assert!(ftps.tls_enabled());
    }

    #[test]
    fn telegram_bookmark_roundtrip() {
        let bm = Bookmark::new(
            "tg1",
            "My Telegram Drive",
            ProtocolKind::Telegram,
            "telegram.org",
            "",
            AuthMethod::Telegram {
                api_id: 12345,
                target: TelegramTarget::Channel,
                chat_id: Some(-100999),
                encrypt_files: true,
                use_topics: false,
                format: TelegramFormat::Gravbay,
                gravspace_db_path: None,
            },
        );
        assert!(bm.tls_enabled());
        assert_eq!(bm.keychain_key(), "telegram:tg1");
        assert_eq!(bm.encryption_keychain_key(), "telegram:tg1:enc");
        let raw = toml::to_string(&bm).expect("serialize telegram bookmark");
        let parsed: Bookmark = toml::from_str(&raw).expect("deserialize telegram bookmark");
        assert_eq!(parsed, bm);
    }

    #[test]
    fn legacy_telegram_bookmark_defaults_encrypt_files_false() {
        let legacy = r#"
id = "tg0"
name = "Drive"
protocol = "telegram"
host = "telegram.org"
port = 443
username = ""

[auth]
type = "telegram"
api_id = 12345
"#;
        let bm: Bookmark = toml::from_str(legacy).expect("legacy telegram bookmark parses");
        assert!(matches!(
            bm.auth,
            AuthMethod::Telegram {
                target: TelegramTarget::Channel,
                encrypt_files: false,
                use_topics: false,
                format: TelegramFormat::Gravbay,
                gravspace_db_path: None,
                ..
            }
        ));
    }
}
