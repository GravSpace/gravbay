//! Editable bookmark form draft, validation, and conversion to `Bookmark`.

use gravbay_core::{AuthMethod, Bookmark, ProtocolKind};

/// Connection test status shown inline inside the bookmark modal footer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TestConnState {
    #[default]
    Idle,
    Testing,
    Ok(usize),
    Failed(String),
}

/// Editable fields for creating or editing a bookmark (password stays transient).
#[derive(Debug, Clone)]
pub struct BookmarkDraft {
    pub id: Option<String>,
    pub name: String,
    pub group: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub protocol: ProtocolKind,
    pub auth_mode: &'static str,
    pub key_path: String,
    pub password: String,
    pub bucket: String,
    pub region: String,
    pub endpoint: String,
    pub base_path: String,
    pub api_id: String,
    pub tg_target: gravbay_core::TelegramTarget,
    pub chat_id: String,
    pub tg_format: gravbay_core::TelegramFormat,
    pub tg_db_path: String,
    pub encrypt_files: bool,
    pub use_topics: bool,
    pub enc_passphrase: String,
    pub gd_signing_in: bool,
    pub gd_has_token: bool,
    pub gd_pending_token: Option<String>,
    pub gd_use_custom_oauth: bool,
    pub gd_full_access: bool,
    pub force_path_style: bool,
    pub use_tls: Option<bool>,
    pub implicit_tls: bool,
    pub pinned_paths: Vec<String>,
    pub read_only: bool,
    pub env_tag: Option<String>,
    pub jump_bookmark_id: Option<String>,
    pub test_state: TestConnState,
}

impl BookmarkDraft {
    pub fn empty() -> Self {
        Self {
            id: None,
            name: String::new(),
            group: String::new(),
            host: String::new(),
            port: "22".to_string(),
            username: String::new(),
            protocol: ProtocolKind::Sftp,
            auth_mode: "password",
            key_path: "~/.ssh/id_ed25519".to_string(),
            password: String::new(),
            bucket: String::new(),
            region: "us-east-1".to_string(),
            endpoint: String::new(),
            base_path: String::new(),
            api_id: String::new(),
            tg_target: gravbay_core::TelegramTarget::Channel,
            chat_id: String::new(),
            tg_format: gravbay_core::TelegramFormat::Gravbay,
            tg_db_path: String::new(),
            encrypt_files: false,
            use_topics: false,
            enc_passphrase: String::new(),
            gd_signing_in: false,
            gd_has_token: false,
            gd_pending_token: None,
            gd_use_custom_oauth: !gravbay_protocols::googledrive::has_builtin_oauth_client(),
            gd_full_access: false,
            force_path_style: false,
            use_tls: None,
            implicit_tls: false,
            pinned_paths: Vec::new(),
            read_only: false,
            env_tag: None,
            jump_bookmark_id: None,
            test_state: TestConnState::Idle,
        }
    }

    pub fn from_bookmark(bm: &Bookmark) -> Self {
        let (auth_mode, key_path, username, api_id, tg_target, chat_id, encrypt_files, use_topics) =
            match &bm.auth {
                AuthMethod::Password => (
                    "password",
                    String::new(),
                    bm.username.clone(),
                    String::new(),
                    gravbay_core::TelegramTarget::Channel,
                    String::new(),
                    false,
                    false,
                ),
                AuthMethod::SshKey { key_path } => (
                    "ssh_key",
                    key_path.display().to_string(),
                    bm.username.clone(),
                    String::new(),
                    gravbay_core::TelegramTarget::Channel,
                    String::new(),
                    false,
                    false,
                ),
                AuthMethod::SshAgent => (
                    "ssh_agent",
                    String::new(),
                    bm.username.clone(),
                    String::new(),
                    gravbay_core::TelegramTarget::Channel,
                    String::new(),
                    false,
                    false,
                ),
                AuthMethod::S3AccessKey { access_key_id } => (
                    "s3_key",
                    String::new(),
                    access_key_id.clone(),
                    String::new(),
                    gravbay_core::TelegramTarget::Channel,
                    String::new(),
                    false,
                    false,
                ),
                AuthMethod::Telegram {
                    api_id,
                    target,
                    chat_id,
                    encrypt_files,
                    use_topics,
                    ..
                } => (
                    "telegram",
                    String::new(),
                    bm.username.clone(),
                    api_id.to_string(),
                    *target,
                    chat_id.map(|c| c.to_string()).unwrap_or_default(),
                    *encrypt_files,
                    *use_topics,
                ),
                AuthMethod::GoogleDrive {
                    client_id,
                    root_folder,
                    ..
                } => (
                    "googledrive",
                    root_folder.clone(),
                    client_id.clone(),
                    String::new(),
                    gravbay_core::TelegramTarget::Channel,
                    String::new(),
                    false,
                    false,
                ),
            };
        let (tg_format, tg_db_path) = match &bm.auth {
            AuthMethod::Telegram {
                format,
                gravspace_db_path,
                ..
            } => (
                *format,
                gravspace_db_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            _ => (gravbay_core::TelegramFormat::Gravbay, String::new()),
        };
        let gd_full_access = matches!(
            bm.auth,
            AuthMethod::GoogleDrive {
                full_access: true,
                ..
            }
        );
        let base_path = match &bm.auth {
            AuthMethod::GoogleDrive { root_folder, .. } => root_folder.clone(),
            _ => bm.initial_path.clone().unwrap_or_default(),
        };
        let has_builtin_gd = gravbay_protocols::googledrive::has_builtin_oauth_client();
        let gd_use_custom_oauth = if bm.protocol == ProtocolKind::GoogleDrive {
            !username.trim().is_empty() || !has_builtin_gd
        } else {
            !has_builtin_gd
        };
        let gd_has_token = bm.protocol == ProtocolKind::GoogleDrive
            && matches!(
                gravbay_core::CredentialStore::get_secret(
                    &crate::keyring_store::KeyringStore,
                    &bm.keychain_key(),
                ),
                Ok(Some(s)) if !s.expose_secret().is_empty()
            );
        Self {
            id: Some(bm.id.clone()),
            name: bm.name.clone(),
            group: bm.group.clone().unwrap_or_default(),
            host: bm.host.clone(),
            port: bm.port.to_string(),
            username,
            protocol: bm.protocol,
            auth_mode,
            key_path,
            password: String::new(),
            bucket: bm.bucket.clone().unwrap_or_default(),
            region: bm.region.clone().unwrap_or_else(|| "us-east-1".to_string()),
            endpoint: bm.endpoint.clone().unwrap_or_default(),
            base_path,
            api_id,
            tg_target,
            chat_id,
            tg_format,
            tg_db_path,
            encrypt_files: encrypt_files || bm.encrypt_files,
            use_topics,
            enc_passphrase: String::new(),
            gd_signing_in: false,
            gd_has_token,
            gd_pending_token: None,
            gd_use_custom_oauth,
            gd_full_access,
            force_path_style: bm.force_path_style,
            use_tls: bm.use_tls,
            implicit_tls: bm.implicit_tls,
            pinned_paths: bm.pinned_paths.clone(),
            read_only: bm.read_only,
            env_tag: bm.env_tag.clone(),
            jump_bookmark_id: bm.jump_bookmark_id.clone(),
            test_state: TestConnState::Idle,
        }
    }

    pub fn to_bookmark(&self) -> Result<Bookmark, String> {
        let is_s3 = self.protocol == ProtocolKind::S3;
        let is_tg = self.protocol == ProtocolKind::Telegram;
        let is_gd = self.protocol == ProtocolKind::GoogleDrive;
        let is_local = self.protocol == ProtocolKind::Local;
        let host = if is_tg {
            "telegram.org"
        } else if is_gd {
            "drive.google.com"
        } else if is_local {
            "localhost"
        } else {
            self.host.trim()
        };
        let bucket = self.bucket.trim();
        let requires_gd_client_id =
            self.gd_use_custom_oauth || !gravbay_protocols::googledrive::has_builtin_oauth_client();
        if is_gd && requires_gd_client_id && self.username.trim().is_empty() {
            return Err("Google OAuth Client ID cannot be empty.".to_string());
        }
        if !is_s3 && !is_tg && !is_gd && !is_local && host.is_empty() {
            return Err("Host cannot be empty.".to_string());
        }
        let port: u16 = if is_local {
            0
        } else if (is_s3 || is_tg || is_gd) && self.port.trim().is_empty() {
            443
        } else {
            self.port
                .trim()
                .parse()
                .map_err(|_| "Port must be a number between 1 and 65535.".to_string())?
        };
        let fallback_name = if is_s3 {
            if !bucket.is_empty() {
                bucket
            } else if !self.endpoint.trim().is_empty() {
                self.endpoint.trim()
            } else {
                "S3 Root"
            }
        } else if is_tg {
            "Telegram Drive"
        } else if is_gd {
            "Google Drive"
        } else if is_local {
            "Local Folder"
        } else {
            host
        };
        let name = if self.name.trim().is_empty() {
            fallback_name.to_string()
        } else {
            self.name.trim().to_string()
        };
        let id = self.id.clone().unwrap_or_else(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            format!("{}-{now}", name.to_lowercase().replace(' ', "-"))
        });
        let auth = if is_tg {
            let api_id: i32 = self
                .api_id
                .trim()
                .parse()
                .map_err(|_| "Telegram API ID must be a positive integer.".to_string())?;
            if api_id <= 0 {
                return Err("Telegram API ID must be a positive integer.".to_string());
            }
            let chat_id = if self.tg_target == gravbay_core::TelegramTarget::SavedMessages
                || self.chat_id.trim().is_empty()
            {
                None
            } else {
                Some(
                    self.chat_id
                        .trim()
                        .parse::<i64>()
                        .map_err(|_| "Channel ID must be a numeric ID or blank.".to_string())?,
                )
            };
            if self.encrypt_files
                && self.tg_format == gravbay_core::TelegramFormat::Gravbay
                && self.id.is_none()
                && self.enc_passphrase.is_empty()
            {
                return Err(
                    "Encryption passphrase is required when encryption is enabled.".to_string(),
                );
            }
            let gravspace_db_path = (self.tg_format == gravbay_core::TelegramFormat::Gravspace
                && !self.tg_db_path.trim().is_empty())
            .then(|| std::path::PathBuf::from(self.tg_db_path.trim()));
            AuthMethod::Telegram {
                api_id,
                target: self.tg_target,
                chat_id,
                encrypt_files: self.encrypt_files,
                use_topics: self.tg_target == gravbay_core::TelegramTarget::Supergroup
                    && self.use_topics,
                format: self.tg_format,
                gravspace_db_path,
            }
        } else if is_gd {
            let root = self.base_path.trim();
            let client_id = if self.gd_use_custom_oauth
                || !gravbay_protocols::googledrive::has_builtin_oauth_client()
            {
                self.username.trim().to_string()
            } else {
                String::new()
            };
            AuthMethod::GoogleDrive {
                client_id,
                root_folder: if root.is_empty() {
                    "gravbay".to_string()
                } else {
                    root.to_string()
                },
                full_access: self.gd_full_access,
            }
        } else if is_s3 {
            AuthMethod::S3AccessKey {
                access_key_id: self.username.trim().to_string(),
            }
        } else if self.protocol == ProtocolKind::Sftp {
            match self.auth_mode {
                "ssh_key" => AuthMethod::SshKey {
                    key_path: std::path::PathBuf::from(self.key_path.trim()),
                },
                "ssh_agent" => AuthMethod::SshAgent,
                _ => AuthMethod::Password,
            }
        } else {
            AuthMethod::Password
        };
        let mut bm = Bookmark::new(id, name, self.protocol, host, self.username.trim(), auth);
        bm.port = port;
        let grp = self.group.trim();
        bm.group = (!grp.is_empty()).then(|| grp.to_string());
        let ep = self.endpoint.trim();
        bm.endpoint = (!ep.is_empty()).then(|| ep.to_string());
        let region = self.region.trim();
        bm.region = (is_s3 && !region.is_empty()).then(|| region.to_string());
        bm.bucket = (is_s3 && !bucket.is_empty()).then(|| bucket.to_string());
        bm.force_path_style = is_s3 && self.force_path_style;
        let base = self.base_path.trim();
        bm.initial_path = (!is_gd && !base.is_empty()).then(|| base.to_string());
        bm.use_tls = self.use_tls;
        bm.implicit_tls = self.protocol == ProtocolKind::Ftps && self.implicit_tls;
        bm.pinned_paths = self.pinned_paths.clone();
        bm.read_only = self.read_only;
        bm.env_tag = self.env_tag.clone().filter(|s| !s.trim().is_empty());
        bm.jump_bookmark_id = (self.protocol == ProtocolKind::Sftp)
            .then(|| self.jump_bookmark_id.clone())
            .flatten()
            .filter(|s| !s.trim().is_empty());
        bm.encrypt_files = self.encrypt_files && !is_tg && !is_local;
        Ok(bm)
    }
}
