//! Bookmark CRUD, duplication, grouping, and `~/.ssh/config` import state.

use std::fs;
use std::path::PathBuf;

use gravbay_core::{parse_ssh_config, AppConfig, AuthMethod, Bookmark, CoreResult, ProtocolKind};

/// Manages persisted bookmarks without storing plaintext secrets.
#[derive(Debug, Clone)]
pub struct BookmarksState {
    pub config: AppConfig,
    pub selected_id: Option<String>,
    config_path: Option<PathBuf>,
}

impl BookmarksState {
    pub fn load() -> Self {
        let config_path = AppConfig::default_path().ok();
        let config = config_path
            .as_deref()
            .and_then(|p| AppConfig::load_from(p).ok())
            .unwrap_or_default();
        let selected_id = config.bookmarks.first().map(|b| b.id.clone());
        Self {
            config,
            selected_id,
            config_path,
        }
    }

    pub fn save(&self) -> CoreResult<()> {
        if let Some(path) = &self.config_path {
            self.config.save_to(path)?;
        }
        Ok(())
    }

    pub fn upsert(&mut self, bookmark: Bookmark) -> CoreResult<()> {
        if let Some(existing) = self
            .config
            .bookmarks
            .iter_mut()
            .find(|b| b.id == bookmark.id)
        {
            *existing = bookmark.clone();
        } else {
            self.config.bookmarks.push(bookmark.clone());
        }
        self.selected_id = Some(bookmark.id);
        self.save()
    }

    pub fn duplicate(&mut self, id: &str) -> CoreResult<Option<Bookmark>> {
        let Some(orig) = self.config.bookmarks.iter().find(|b| b.id == id).cloned() else {
            return Ok(None);
        };
        let mut copy = orig;
        copy.id = next_id(&copy.id);
        copy.name = format!("{} (copy)", copy.name);
        self.config.bookmarks.push(copy.clone());
        self.selected_id = Some(copy.id.clone());
        self.save()?;
        Ok(Some(copy))
    }

    pub fn delete(&mut self, id: &str) -> CoreResult<bool> {
        let before = self.config.bookmarks.len();
        self.config.bookmarks.retain(|b| b.id != id);
        if self.selected_id.as_deref() == Some(id) {
            self.selected_id = self.config.bookmarks.first().map(|b| b.id.clone());
        }
        let removed = self.config.bookmarks.len() < before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Import concrete host entries from `~/.ssh/config`, skipping duplicates by host+port+user.
    pub fn import_ssh_config(&mut self) -> CoreResult<usize> {
        let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        else {
            return Ok(0);
        };
        let ssh_path = PathBuf::from(home).join(".ssh").join("config");
        if !ssh_path.exists() {
            return Ok(0);
        }
        let raw = fs::read_to_string(&ssh_path)?;
        let entries = parse_ssh_config(&raw);
        let mut added = 0_usize;
        for host in entries {
            let username = host.user.unwrap_or_default();
            let exists = self.config.bookmarks.iter().any(|b| {
                b.protocol == ProtocolKind::Sftp
                    && b.host == host.hostname
                    && b.port == host.port
                    && b.username == username
            });
            if exists {
                continue;
            }
            let auth = match host.identity_file {
                Some(key_path) => AuthMethod::SshKey { key_path },
                None => AuthMethod::SshAgent,
            };
            let mut bm = Bookmark::new(
                next_id(&host.alias),
                host.alias,
                ProtocolKind::Sftp,
                host.hostname,
                username,
                auth,
            );
            bm.port = host.port;
            bm.group = Some("SSH Config".to_string());
            self.config.bookmarks.push(bm);
            added += 1;
        }
        if added > 0 {
            self.save()?;
        }
        Ok(added)
    }
}

fn next_id(seed: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let slug: String = seed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("{slug}-{nanos}")
}
