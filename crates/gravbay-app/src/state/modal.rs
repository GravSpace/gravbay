//! Modal dialog state and toast notifications.

use std::time::Instant;

use gravbay_core::{Bookmark, RemoteEntry, RemotePath};
use gravbay_transfer::PendingConflict;

pub use super::bookmark_draft::{BookmarkDraft, TestConnState};

/// Active overlay modal shown over the main shell.
#[derive(Debug, Clone)]
pub enum ActiveModal {
    BookmarkForm(BookmarkDraft),
    TelegramLogin(crate::state::telegram::TelegramAuthDraft),
    TelegramAccess(crate::state::telegram::TelegramAccessDraft),
    HostKeyConfirm(HostKeyPrompt),
    Conflict(PendingConflict),
    ConfirmDelete {
        path: RemotePath,
        name: String,
        is_dir: bool,
    },
    CopyTo(crate::state::clipboard::CopyToDraft),
    TextPrompt {
        kind: TextPromptKind,
    },
    Chmod(crate::state::chmod::ChmodDraft),
    Info(InfoDraft),
    Update(crate::updater::UpdateDraft),
    Settings {
        tab: SettingsTab,
    },
    PoolManager(crate::state::pool::PoolDraft),
    BatchRename(crate::app_batch_rename::BatchRenameDraft),
    FolderSync(crate::app_folder_sync::FolderSyncDraft),
    CommandPalette {
        query: String,
    },
}

/// Active tab inside the Settings / Preferences modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Transfers,
    Security,
}

/// Kind of single-field text modal.
#[derive(Debug, Clone)]
pub enum TextPromptKind {
    NewFolder,
    Rename { from: RemotePath },
    Filter,
    ExportGbePassphrase,
    ImportGbePassphrase { path: std::path::PathBuf },
}

/// Default TTL presets for S3/MinIO presigned GET URLs (`1h`, `24h`, `7d`).
pub const PRESIGN_TTL_PRESETS: &[(u64, &str)] = &[(3_600, "1h"), (86_400, "24h"), (604_800, "7d")];

/// State for comparing a remote file's SHA-256 against a chosen local file.
#[derive(Debug, Clone)]
pub struct LocalHashCompare {
    pub file_name: String,
    pub sha256: Option<String>,
    pub computing: bool,
    pub error: Option<String>,
}

/// Interactive state for the Get Info modal (metadata + on-demand SHA-256 & presign).
#[derive(Debug, Clone)]
pub struct InfoDraft {
    pub entry: RemoteEntry,
    pub sha256: Option<String>,
    pub computing_sha256: bool,
    pub sha256_error: Option<String>,
    pub local_compare: Option<LocalHashCompare>,
    pub presign_ttl_secs: u64,
    pub presigning: bool,
    pub presigned_url: Option<String>,
    pub presign_error: Option<String>,
}

impl InfoDraft {
    pub fn new(entry: RemoteEntry) -> Self {
        Self {
            entry,
            sha256: None,
            computing_sha256: false,
            sha256_error: None,
            local_compare: None,
            presign_ttl_secs: 3_600,
            presigning: false,
            presigned_url: None,
            presign_error: None,
        }
    }
}

/// TOFU host key confirmation prompt (`expected` is `Some` when a key changed).
#[derive(Debug, Clone)]
pub struct HostKeyPrompt {
    pub bookmark: Bookmark,
    pub host: String,
    pub port: u16,
    pub expected: Option<String>,
    pub actual: String,
}

/// Severity for bottom-right toast messages (`DESIGN.md` §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

/// Ephemeral toast notification. Errors stay visible until dismissed.
#[derive(Debug, Clone)]
pub struct Toast {
    pub kind: ToastKind,
    pub message: String,
    pub created_at: Instant,
}

impl Toast {
    pub fn info(message: impl Into<String>) -> Self {
        Self::new(ToastKind::Info, message)
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(ToastKind::Success, message)
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(ToastKind::Error, message)
    }

    fn new(kind: ToastKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            created_at: Instant::now(),
        }
    }

    pub fn is_expired(&self) -> bool {
        self.kind != ToastKind::Error && self.created_at.elapsed().as_secs() >= 4
    }
}
