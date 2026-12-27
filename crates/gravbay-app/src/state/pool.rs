//! UI draft state for the Material You Storage Pool Manager modal.

use gravbay_core::{PoolMemberConfig, PoolQuotaSummary, RoutingPolicy, StoragePool};

/// Active tab inside the Storage Pool Manager modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoolModalTab {
    #[default]
    Members,
    Quota,
    Encryption,
}

/// Editable member row inside `PoolDraft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolMemberDraft {
    pub bookmark_id: String,
    pub label: String,
    pub protocol: String,
    pub self_encrypted: bool,
    pub root_prefix: String,
    /// Optional manual capacity cap in GiB as text (`""` = unlimited / auto).
    pub quota_gb: String,
    pub priority: u32,
    pub enabled: bool,
    pub included: bool,
}

impl PoolMemberDraft {
    pub fn to_config(&self) -> PoolMemberConfig {
        let trimmed = self.quota_gb.trim();
        let quota_limit_bytes = if trimmed.is_empty() {
            None
        } else {
            trimmed
                .parse::<f64>()
                .ok()
                .filter(|v| *v > 0.0 && v.is_finite())
                .map(|gb| (gb * 1024.0 * 1024.0 * 1024.0) as u64)
        };
        let prefix = self.root_prefix.trim();
        PoolMemberConfig {
            bookmark_id: self.bookmark_id.clone(),
            root_prefix: if prefix.is_empty() {
                "/gravbay-pool".to_string()
            } else {
                prefix.to_string()
            },
            quota_limit_bytes,
            priority: self.priority,
            enabled: self.enabled,
        }
    }
}

/// Editable state for creating or managing a [`StoragePool`].
#[derive(Debug, Clone)]
pub struct PoolDraft {
    pub id: Option<String>,
    pub name: String,
    pub routing: RoutingPolicy,
    pub members: Vec<PoolMemberDraft>,
    pub tab: PoolModalTab,
    pub quota: Option<PoolQuotaSummary>,
    pub loading_quota: bool,
    pub syncing: bool,
    pub last_sync_note: Option<String>,
}

impl PoolDraft {
    /// Convert draft fields into a persistable [`StoragePool`] definition.
    pub fn to_pool(&self) -> Result<StoragePool, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Pool name cannot be empty.".to_string());
        }
        let mut members: Vec<PoolMemberConfig> = self
            .members
            .iter()
            .filter(|m| m.included)
            .map(PoolMemberDraft::to_config)
            .collect();
        if members.is_empty() {
            return Err("Select at least one storage bookmark for the pool.".to_string());
        }
        members.sort_by_key(|m| m.priority);
        let id = self.id.clone().unwrap_or_else(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            format!(
                "pool-{}-{now}",
                name.to_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect::<String>()
            )
        });
        Ok(StoragePool {
            id,
            name: name.to_string(),
            routing: self.routing,
            members,
        })
    }
}
