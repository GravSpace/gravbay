//! 9Drive-style unified Storage Pool (`RemoteFs` over N backend bookmarks + SQLite index + `GBE1`).

mod fs_impl;
mod index;
mod index_search;
mod router;
mod sync;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gravbay_core::{
    CoreError, CoreResult, PoolEncryptionSettings, PoolMemberConfig, PoolMemberQuota,
    PoolQuotaSummary, RemoteFs, RoutingPolicy, SecretString, StoragePool,
};

pub use index::PoolIndex;
pub use router::select_member;

/// Connected runtime handle for one member inside a [`PoolClient`].
#[derive(Clone)]
pub struct ConnectedPoolMember {
    /// Pool member placement configuration.
    pub config: PoolMemberConfig,
    /// Human-readable label (bookmark name) shown in Quota Tracker & `/Inbox/<label>`.
    pub label: String,
    /// True when the member already encrypts payloads at its own layer (e.g. Telegram `encrypt_files`).
    pub member_self_encrypted: bool,
    /// Live connected backend session.
    pub fs: Arc<dyn RemoteFs>,
}

/// Virtual `RemoteFs` pooling multiple Gravbay storage backends behind one file tree.
pub struct PoolClient {
    pool_id: String,
    routing: RoutingPolicy,
    encryption: PoolEncryptionSettings,
    passphrase: Option<SecretString>,
    members: Vec<ConnectedPoolMember>,
    index: Arc<Mutex<PoolIndex>>,
}

/// Resolve the local SQLite database path for a storage pool (`<config_dir>/pools/<id>.db`).
pub fn pool_db_path(pool_id: &str) -> CoreResult<PathBuf> {
    let base = directories::ProjectDirs::from("io", "gravbay", "gravbay")
        .ok_or_else(|| CoreError::Config {
            message: "could not determine platform configuration directory".to_string(),
        })?;
    let safe_id: String = pool_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let dir = base.config_dir().join("pools");
    std::fs::create_dir_all(&dir).map_err(|e| CoreError::Config {
        message: format!("failed to create pool index directory: {e}"),
    })?;
    Ok(dir.join(format!("{safe_id}.db")))
}

impl PoolClient {
    /// Build a `PoolClient` backed by the default on-disk SQLite index for `pool.id`.
    pub fn open(
        pool: &StoragePool,
        encryption: PoolEncryptionSettings,
        passphrase: Option<SecretString>,
        members: Vec<ConnectedPoolMember>,
    ) -> CoreResult<Self> {
        let db_path = pool_db_path(&pool.id)?;
        let index = PoolIndex::open(&db_path)?;
        Self::with_index(pool, encryption, passphrase, members, index)
    }

    /// Build a `PoolClient` with an explicit [`PoolIndex`] (useful for tests).
    pub fn with_index(
        pool: &StoragePool,
        encryption: PoolEncryptionSettings,
        passphrase: Option<SecretString>,
        members: Vec<ConnectedPoolMember>,
        index: PoolIndex,
    ) -> CoreResult<Self> {
        if encryption.mode.is_enabled() && passphrase.is_none() {
            return Err(CoreError::AuthFailed {
                target: pool.name.clone(),
                reason: "pool group encryption is enabled but no passphrase is stored in keychain"
                    .to_string(),
            });
        }
        Ok(Self {
            pool_id: pool.id.clone(),
            routing: pool.routing,
            encryption,
            passphrase,
            members,
            index: Arc::new(Mutex::new(index)),
        })
    }

    /// Pool identifier.
    #[must_use]
    pub fn pool_id(&self) -> &str {
        &self.pool_id
    }

    /// Compute combined and per-member quota summary (polling live quota APIs when supported).
    pub async fn quota_summary(&self) -> CoreResult<PoolQuotaSummary> {
        let usage_map = self
            .index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .member_usage_map()?;

        let mut set = tokio::task::JoinSet::new();
        for (idx, m) in self.members.iter().enumerate() {
            let fs = Arc::clone(&m.fs);
            set.spawn(async move { (idx, fs.storage_quota().await.ok().flatten()) });
        }
        let mut live_quotas: Vec<Option<gravbay_core::StorageQuota>> =
            vec![None; self.members.len()];
        while let Some(res) = set.join_next().await {
            if let Ok((idx, q)) = res {
                if let Some(slot) = live_quotas.get_mut(idx) {
                    *slot = q;
                }
            }
        }
        let mut rows = Vec::with_capacity(self.members.len());
        for (m, live) in self.members.iter().zip(live_quotas) {
            let (indexed_bytes, file_count) =
                usage_map.get(&m.config.bookmark_id).copied().unwrap_or((0, 0));
            let (used_bytes, limit_bytes, live_quota) = match live {
                Some(q) => (
                    q.used_bytes.unwrap_or(indexed_bytes),
                    m.config.quota_limit_bytes.or(q.limit_bytes),
                    q.limit_bytes.is_some() || q.used_bytes.is_some(),
                ),
                None => (indexed_bytes, m.config.quota_limit_bytes, false),
            };
            rows.push(PoolMemberQuota {
                bookmark_id: m.config.bookmark_id.clone(),
                label: m.label.clone(),
                used_bytes,
                limit_bytes,
                live_quota,
                file_count,
                enabled: m.config.enabled,
                priority: m.config.priority,
            });
        }
        Ok(PoolQuotaSummary::from_members(rows))
    }

    /// Scan all enabled member root prefixes and import newly found external files into `/Inbox/<member>`.
    pub async fn sync_all_members(&self) -> CoreResult<usize> {
        let mut added = 0_usize;
        for m in &self.members {
            if !m.config.enabled {
                continue;
            }
            added += sync::sync_member(&self.index, m).await?;
        }
        Ok(added)
    }

    fn member_by_id(&self, id: &str) -> Option<&ConnectedPoolMember> {
        self.members.iter().find(|m| m.config.bookmark_id == id)
    }

    fn should_encrypt_for(&self, member: &ConnectedPoolMember) -> bool {
        if !self.encryption.mode.is_enabled() {
            return false;
        }
        if self.encryption.skip_if_member_encrypted && member.member_self_encrypted {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests;
