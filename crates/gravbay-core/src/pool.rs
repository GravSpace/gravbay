//! Unified Storage Pool models (9Drive-style multi-backend virtual drive + group encryption).

use serde::{Deserialize, Serialize};

/// OS keychain account identifier for the single shared Storage Pool Group encryption passphrase.
///
/// Gravbay intentionally uses one shared passphrase across the Storage Pools group rather than
/// separate passphrases per pool so users manage and share a single unlock key.
pub const POOL_GROUP_KEYCHAIN_KEY: &str = "pool_group:enc";

/// Upload placement policy used when routing a new file across pool members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingPolicy {
    /// Route uploads to the eligible member with the most remaining free space.
    #[default]
    MostAvailable,
    /// Cycle uploads evenly across eligible members in priority order.
    RoundRobin,
    /// Always pick the highest-priority eligible member with enough free space.
    PriorityOrder,
}

impl RoutingPolicy {
    /// Short human-readable label for UI selectors and summaries.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MostAvailable => "Most available",
            Self::RoundRobin => "Round robin",
            Self::PriorityOrder => "Priority order",
        }
    }
}

/// Client-side encryption mode shared by the Storage Pool group (`GBE1` AES-256-GCM).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolEncryptionMode {
    /// Store files unencrypted directly on pool members.
    #[default]
    Off,
    /// Encrypt file payloads with `GBE1` while keeping readable filenames on backends.
    ContentOnly,
    /// Encrypt file payloads with `GBE1` and store opaque `<id>.gbe` filenames on backends.
    ContentAndNames,
}

impl PoolEncryptionMode {
    /// Short label for UI controls and status chips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::ContentOnly => "Content only",
            Self::ContentAndNames => "Content + names",
        }
    }

    /// Returns `true` when encryption is active.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Returns `true` when backend filenames should be obfuscated as `<id>.gbe`.
    #[must_use]
    pub const fn hides_filenames(self) -> bool {
        matches!(self, Self::ContentAndNames)
    }
}

/// Shared encryption configuration for the Storage Pool group (secret passphrase lives in keychain).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoolEncryptionSettings {
    /// Active group encryption mode.
    pub mode: PoolEncryptionMode,
    /// `GBE1` frame chunk size in KiB (default 1024 KiB = 1 MiB).
    pub chunk_size_kib: u32,
    /// Skip pool-layer encryption when a member already encrypts payloads (e.g. Telegram Drive).
    pub skip_if_member_encrypted: bool,
}

impl Default for PoolEncryptionSettings {
    fn default() -> Self {
        Self {
            mode: PoolEncryptionMode::Off,
            chunk_size_kib: 1024,
            skip_if_member_encrypted: true,
        }
    }
}

impl PoolEncryptionSettings {
    /// Effective `GBE1` chunk size in bytes, clamped safely to `[64 KiB, 16 MiB]`.
    #[must_use]
    pub fn chunk_size_bytes(&self) -> u32 {
        self.chunk_size_kib.clamp(64, 16 * 1024) * 1024
    }
}

fn default_pool_root() -> String {
    "/gravbay-pool".to_string()
}

fn default_true() -> bool {
    true
}

/// One existing bookmark attached to a [`StoragePool`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolMemberConfig {
    /// Referenced bookmark ID from `AppConfig::bookmarks`.
    pub bookmark_id: String,
    /// Base directory on the member backend used to store pooled files.
    #[serde(default = "default_pool_root")]
    pub root_prefix: String,
    /// Optional manual capacity cap in bytes (`None` = unlimited / auto-reported if supported).
    #[serde(default)]
    pub quota_limit_bytes: Option<u64>,
    /// Lower numbers take higher priority during `PriorityOrder` routing and tie-breaking.
    #[serde(default)]
    pub priority: u32,
    /// Whether this member currently accepts uploads and listings.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl PoolMemberConfig {
    /// Construct a new enabled member with default `/gravbay-pool` prefix.
    #[must_use]
    pub fn new(bookmark_id: impl Into<String>, priority: u32) -> Self {
        Self {
            bookmark_id: bookmark_id.into(),
            root_prefix: default_pool_root(),
            quota_limit_bytes: None,
            priority,
            enabled: true,
        }
    }
}

/// Saved Storage Pool definition persisted inside `config.toml` (zero secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoragePool {
    /// Stable pool identifier (also used as SQLite index filename `<id>.db`).
    pub id: String,
    /// Human-readable pool name displayed in the sidebar and tabs.
    pub name: String,
    /// Smart upload routing policy.
    #[serde(default)]
    pub routing: RoutingPolicy,
    /// Attached member bookmarks.
    #[serde(default)]
    pub members: Vec<PoolMemberConfig>,
}

impl StoragePool {
    /// Create a new storage pool using [`RoutingPolicy::MostAvailable`].
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            routing: RoutingPolicy::MostAvailable,
            members: Vec::new(),
        }
    }
}

/// Quota snapshot for a single pool member displayed in the Quota Tracker UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolMemberQuota {
    /// Referenced bookmark ID.
    pub bookmark_id: String,
    /// Human-readable bookmark label.
    pub label: String,
    /// Bytes tracked in the pool index (or live backend usage if higher/reported).
    pub used_bytes: u64,
    /// Optional capacity limit in bytes (`None` means unlimited/unknown).
    pub limit_bytes: Option<u64>,
    /// True when usage/limit came directly from a live backend quota API (e.g. Google Drive).
    pub live_quota: bool,
    /// Number of indexed files physically stored on this member.
    pub file_count: u64,
    /// Whether this member is enabled.
    pub enabled: bool,
    /// Routing priority (lower = higher priority).
    pub priority: u32,
}

impl PoolMemberQuota {
    /// Remaining free bytes if a capacity limit is known.
    #[must_use]
    pub fn free_bytes(&self) -> Option<u64> {
        self.limit_bytes.map(|lim| lim.saturating_sub(self.used_bytes))
    }
}

/// Aggregated quota summary across all members in a storage pool.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PoolQuotaSummary {
    /// Total used bytes across enabled members.
    pub total_used_bytes: u64,
    /// Combined limit bytes only when every enabled member reports/configures a limit.
    pub total_limit_bytes: Option<u64>,
    /// Per-member quota breakdown.
    pub members: Vec<PoolMemberQuota>,
}

impl PoolQuotaSummary {
    /// Build an aggregate summary from member quota rows.
    #[must_use]
    pub fn from_members(members: Vec<PoolMemberQuota>) -> Self {
        let mut total_used = 0_u64;
        let mut total_limit = 0_u64;
        let mut has_any_enabled = false;
        let mut all_limited = true;

        for m in &members {
            if !m.enabled {
                continue;
            }
            has_any_enabled = true;
            total_used = total_used.saturating_add(m.used_bytes);
            match m.limit_bytes {
                Some(lim) => total_limit = total_limit.saturating_add(lim),
                None => all_limited = false,
            }
        }
        Self {
            total_used_bytes: total_used,
            total_limit_bytes: if has_any_enabled && all_limited {
                Some(total_limit)
            } else {
                None
            },
            members,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_roundtrips_toml_and_aggregates_quota() {
        let mut pool = StoragePool::new("p1", "Unified Cloud");
        pool.members.push(PoolMemberConfig::new("s3-a", 1));
        pool.members.push(PoolMemberConfig::new("gd-b", 2));
        let raw = toml::to_string(&pool).expect("encode pool");
        let parsed: StoragePool = toml::from_str(&raw).expect("decode pool");
        assert_eq!(parsed, pool);

        let sum = PoolQuotaSummary::from_members(vec![
            PoolMemberQuota {
                bookmark_id: "s3-a".into(),
                label: "R2".into(),
                used_bytes: 100,
                limit_bytes: Some(500),
                live_quota: false,
                file_count: 2,
                enabled: true,
                priority: 1,
            },
            PoolMemberQuota {
                bookmark_id: "gd-b".into(),
                label: "GDrive".into(),
                used_bytes: 200,
                limit_bytes: Some(1000),
                live_quota: true,
                file_count: 3,
                enabled: true,
                priority: 2,
            },
        ]);
        assert_eq!(sum.total_used_bytes, 300);
        assert_eq!(sum.total_limit_bytes, Some(1500));
    }

    #[test]
    fn unlimited_member_clears_total_limit() {
        let sum = PoolQuotaSummary::from_members(vec![
            PoolMemberQuota {
                bookmark_id: "a".into(),
                label: "A".into(),
                used_bytes: 50,
                limit_bytes: Some(100),
                live_quota: false,
                file_count: 1,
                enabled: true,
                priority: 0,
            },
            PoolMemberQuota {
                bookmark_id: "b".into(),
                label: "B".into(),
                used_bytes: 25,
                limit_bytes: None,
                live_quota: false,
                file_count: 1,
                enabled: true,
                priority: 1,
            },
        ]);
        assert_eq!(sum.total_used_bytes, 75);
        assert_eq!(sum.total_limit_bytes, None);
    }
}
