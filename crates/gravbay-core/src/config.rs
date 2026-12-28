//! Local TOML configuration storage (zero credentials, zero telemetry).

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::{Bookmark, BookmarkGroup, CoreError, CoreResult, PoolEncryptionSettings, StoragePool};

/// Default number of simultaneous file transfers.
pub const DEFAULT_CONCURRENCY: usize = 3;

/// UI theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Follow the operating system light/dark setting.
    #[default]
    System,
    /// Force light theme.
    Light,
    /// Force dark theme.
    Dark,
}

/// File browser row height preset (`DESIGN.md` §7: 24 px compact, 28 px comfortable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowDensity {
    /// 24 px rows.
    Compact,
    /// 28 px rows.
    #[default]
    Comfortable,
}

/// Default policy when a destination file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictRule {
    /// Prompt the user per conflict.
    #[default]
    Ask,
    /// Replace the destination file.
    Overwrite,
    /// Skip transferring the file.
    Skip,
    /// Append a numeric suffix to the new file.
    Rename,
}

/// Persisted application configuration (stored as TOML without secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Preferred theme mode.
    pub theme: ThemeMode,
    /// File browser row density.
    pub row_density: RowDensity,
    /// Maximum concurrent transfers (default 3).
    pub max_concurrent_transfers: usize,
    /// Optional global bandwidth cap in KiB/s (`None` = unlimited).
    #[serde(default)]
    pub max_bandwidth_kbps: Option<u64>,
    /// Default file conflict handling policy.
    pub default_conflict_rule: ConflictRule,
    /// Whether hidden files (dotfiles) are shown by default.
    pub show_hidden_files: bool,
    /// Disable non-essential animations (`DESIGN.md` §8).
    pub reduce_motion: bool,
    /// Automatically check GitHub Releases for newer Gravbay versions on startup.
    pub auto_check_updates: bool,
    /// Send an OS notification when a transfer batch finishes while unfocused (`N4`).
    #[serde(default = "default_true")]
    pub notify_on_complete: bool,
    /// Verify SHA-256 checksum automatically after upload/download for files ≤ 500 MiB (`N8`).
    #[serde(default)]
    pub verify_sha256: bool,
    /// Version tag dismissed by the user ("Skip this version").
    pub skipped_update_version: Option<String>,
    /// Named bookmark groups for the sidebar.
    pub groups: Vec<BookmarkGroup>,
    /// Saved bookmarks (no passwords or secret keys).
    pub bookmarks: Vec<Bookmark>,
    /// Shared client-side encryption settings for the Storage Pool group (key in OS keychain).
    #[serde(default)]
    pub pool_encryption: PoolEncryptionSettings,
    /// Saved 9Drive-style unified storage pools (zero secrets).
    #[serde(default)]
    pub pools: Vec<StoragePool>,
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            row_density: RowDensity::Comfortable,
            max_concurrent_transfers: DEFAULT_CONCURRENCY,
            max_bandwidth_kbps: None,
            default_conflict_rule: ConflictRule::Ask,
            show_hidden_files: false,
            reduce_motion: false,
            auto_check_updates: true,
            notify_on_complete: true,
            verify_sha256: false,
            skipped_update_version: None,
            groups: Vec::new(),
            bookmarks: Vec::new(),
            pool_encryption: PoolEncryptionSettings::default(),
            pools: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Resolve the platform-standard configuration directory for Gravbay.
    pub fn config_dir() -> CoreResult<PathBuf> {
        let dirs =
            ProjectDirs::from("io", "gravbay", "gravbay").ok_or_else(|| CoreError::Config {
                message: "could not determine platform configuration directory".to_string(),
            })?;
        Ok(dirs.config_dir().to_path_buf())
    }

    /// Resolve the default `config.toml` path.
    pub fn default_path() -> CoreResult<PathBuf> {
        Ok(Self::config_dir()?.join("config.toml"))
    }

    /// Load configuration from `path`, returning defaults when missing.
    pub fn load_from(path: &Path) -> CoreResult<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|err| CoreError::Config {
            message: format!("failed to read {}: {err}", path.display()),
        })?;
        toml::from_str(&raw).map_err(|err| CoreError::Config {
            message: format!("failed to parse {}: {err}", path.display()),
        })
    }

    /// Save configuration as pretty TOML, creating parent directories if needed.
    pub fn save_to(&self, path: &Path) -> CoreResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Config {
                message: format!("failed to create {}: {err}", parent.display()),
            })?;
        }
        let encoded = toml::to_string_pretty(self).map_err(|err| CoreError::Config {
            message: format!("failed to encode config: {err}"),
        })?;
        fs::write(path, encoded).map_err(|err| CoreError::Config {
            message: format!("failed to write {}: {err}", path.display()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, DEFAULT_CONCURRENCY};

    #[test]
    fn default_config_roundtrips_toml() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.max_concurrent_transfers, DEFAULT_CONCURRENCY);
        let serialized = toml::to_string_pretty(&cfg).expect("encode toml");
        let decoded: AppConfig = toml::from_str(&serialized).expect("decode toml");
        assert_eq!(decoded, cfg);
    }

    #[test]
    fn deserializes_legacy_config_without_m5_fields() {
        let raw = r#"
theme = "dark"
max_concurrent_transfers = 2
"#;
        let decoded: AppConfig = toml::from_str(raw).expect("decode legacy config");
        assert!(!decoded.reduce_motion);
        assert_eq!(decoded.theme, super::ThemeMode::Dark);
        assert_eq!(decoded.max_concurrent_transfers, 2);
    }
}
