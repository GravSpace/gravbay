//! One-click helper to create a single-member encrypted Storage Pool from a bookmark (`N12`).

use gpui_kit::Context;
use gravbay_core::{PoolEncryptionMode, PoolMemberConfig, RoutingPolicy, StoragePool};

use crate::app::GravbayApp;
use crate::state::Toast;

impl GravbayApp {
    /// Wrap a bookmark inside a 1-member encrypted Storage Pool using the group `GBE1` key.
    pub(crate) fn encrypt_bookmark_via_pool(&mut self, bookmark_id: &str, cx: &mut Context<Self>) {
        let Some(bm) = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .find(|b| b.id == bookmark_id)
            .cloned()
        else {
            return;
        };
        if !self.bookmarks.config.pool_encryption.mode.is_enabled() {
            self.bookmarks.config.pool_encryption.mode = PoolEncryptionMode::ContentOnly;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let pool = StoragePool {
            id: format!("enc-{}-{now}", gravbay_core::slugify(&bm.name)),
            name: format!("{} (Encrypted)", bm.name),
            routing: RoutingPolicy::PriorityOrder,
            members: vec![PoolMemberConfig {
                bookmark_id: bm.id.clone(),
                root_prefix: "/gravbay-encrypted".to_string(),
                quota_limit_bytes: None,
                priority: 0,
                enabled: true,
            }],
        };
        self.bookmarks.config.pools.push(pool.clone());
        let _ = self.bookmarks.save();
        self.show_toast(Toast::success(format!(
            "Created encrypted pool \"{}\" — set passphrase in Settings → Security if not set",
            pool.name
        )));
        cx.notify();
    }
}
