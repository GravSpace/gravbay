//! Controller logic for Storage Pools and the shared Pool Group encryption key.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AnyElement, ClipboardItem, Context, IntoElement, Window};
use gravbay_core::{
    AuthMethod, Bookmark, CredentialStore, PoolEncryptionMode, PoolShareBundle, ProtocolKind,
    RemoteFs, RemotePath, SecretString, StoragePool, POOL_GROUP_KEYCHAIN_KEY,
};
use gravbay_protocols::pool::PoolClient;

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::create_input;
use crate::components::pool_modal::{render_pool_modal, PoolModalCallbacks};
use crate::keyring_store::KeyringStore;
use crate::state::modal::SettingsTab;
use crate::state::pool::{PoolDraft, PoolMemberDraft, PoolModalTab};
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn has_pool_group_key(&self) -> bool {
        matches!(
            KeyringStore.get_secret(POOL_GROUP_KEYCHAIN_KEY),
            Ok(Some(s)) if !s.expose_secret().is_empty()
        )
    }

    pub(crate) fn open_pool_modal(
        &mut self,
        existing: Option<&StoragePool>,
        tab: PoolModalTab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let members: Vec<PoolMemberDraft> = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .enumerate()
            .map(|(i, bm)| {
                let matched = existing
                    .and_then(|p| p.members.iter().find(|m| m.bookmark_id == bm.id));
                let self_encrypted = matches!(
                    bm.auth,
                    AuthMethod::Telegram {
                        encrypt_files: true,
                        ..
                    }
                );
                let quota_gb = matched
                    .and_then(|m| m.quota_limit_bytes)
                    .map(|b| format!("{:.1}", b as f64 / (1024.0 * 1024.0 * 1024.0)))
                    .unwrap_or_default();
                PoolMemberDraft {
                    bookmark_id: bm.id.clone(),
                    label: bm.name.clone(),
                    protocol: bm.protocol.display_name().to_string(),
                    self_encrypted,
                    root_prefix: matched
                        .map(|m| m.root_prefix.clone())
                        .unwrap_or_else(|| "/gravbay-pool".to_string()),
                    quota_gb,
                    priority: matched.map(|m| m.priority).unwrap_or(i as u32),
                    enabled: matched.map(|m| m.enabled).unwrap_or(true),
                    included: matched.is_some(),
                }
            })
            .collect();
        let name = existing.map(|p| p.name.clone()).unwrap_or_default();
        let draft = PoolDraft {
            id: existing.map(|p| p.id.clone()),
            name: name.clone(),
            routing: existing.map(|p| p.routing).unwrap_or_default(),
            members,
            tab,
            quota: None,
            loading_quota: false,
            syncing: false,
            last_sync_note: None,
        };
        self.pool_name_input = Some(create_input(w, cx, "My Unified Drive", &name));
        self.modal = Some(ActiveModal::PoolManager(draft));
        cx.notify();
    }

    pub(crate) fn save_pool_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PoolManager(mut draft)) = self.modal.clone() else {
            return;
        };
        if let Some(inp) = &self.pool_name_input {
            draft.name = inp.read(cx).value().to_string();
        }
        let pool = match draft.to_pool() {
            Ok(p) => p,
            Err(msg) => {
                self.show_toast(Toast::error(msg));
                cx.notify();
                return;
            }
        };
        if let Some(pos) = self.bookmarks.config.pools.iter().position(|p| p.id == pool.id) {
            self.bookmarks.config.pools[pos] = pool;
        } else {
            self.bookmarks.config.pools.push(pool);
        }
        match self.bookmarks.save() {
            Ok(()) => {
                self.modal = None;
                self.pool_name_input = None;
                self.show_toast(Toast::success("Storage pool saved"));
            }
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn delete_pool_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PoolManager(draft)) = self.modal.clone() else {
            return;
        };
        if let Some(id) = draft.id {
            self.bookmarks.config.pools.retain(|p| p.id != id);
            let _ = self.bookmarks.save();
            self.show_toast(Toast::info("Storage pool deleted"));
        }
        self.modal = None;
        self.pool_name_input = None;
        cx.notify();
    }

    pub(crate) fn open_pool_session(&mut self, pool_id: &str, cx: &mut Context<Self>) {
        let Some(pool) = self
            .bookmarks
            .config
            .pools
            .iter()
            .find(|p| p.id == pool_id)
            .cloned()
        else {
            return;
        };
        let enc_cfg = self.bookmarks.config.pool_encryption.clone();
        let group_pass = KeyringStore.get_secret(POOL_GROUP_KEYCHAIN_KEY).ok().flatten();
        if enc_cfg.mode.is_enabled() && group_pass.is_none() {
            self.show_toast(Toast::error(
                "Set the shared Pool Group passphrase in Settings → Security first.",
            ));
            cx.notify();
            return;
        }

        let member_specs: Vec<(gravbay_core::PoolMemberConfig, Bookmark)> = pool
            .members
            .iter()
            .filter_map(|m| {
                self.bookmarks
                    .config
                    .bookmarks
                    .iter()
                    .find(|b| b.id == m.bookmark_id)
                    .cloned()
                    .map(|bm| (m.clone(), bm))
            })
            .collect();
        if member_specs.is_empty() {
            self.show_toast(Toast::error("Pool has no valid bookmarks."));
            cx.notify();
            return;
        }

        let all_bookmarks = self.bookmarks.config.bookmarks.clone();
        let tab_id = self.tabs.active_id();
        self.tabs.active_mut().status_text = format!("Connecting pool {}…", pool.name);
        self.tabs.active_mut().browser.loading = true;
        let host_keys = Arc::clone(&self.host_keys);
        let rt = self.runtime.handle().clone();
        let (tx, rx) = tokio::sync::oneshot::channel();

        rt.spawn(async move {
            let res = async {
                let report = crate::app_pools_connect::connect_pool_members(
                    member_specs,
                    &all_bookmarks,
                    host_keys,
                )
                .await?;
                let ok_count = report.connected.len();
                let skipped = report.skipped;
                let client =
                    Arc::new(PoolClient::open(&pool, enc_cfg, group_pass, report.connected)?);
                let entries = client.list(&RemotePath::root()).await?;
                Ok::<_, gravbay_core::CoreError>((pool, client, entries, ok_count, skipped))
            }
            .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.await else { return };
            let _ = this.update(cx, |app, cx| {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.browser.loading = false;
                    match res {
                        Ok((pool, client, entries, ok_count, skipped)) => {
                            let label = pool.name.clone();
                            app.pool_clients.insert(pool.id.clone(), Arc::clone(&client));
                            let synthetic = Bookmark::new(
                                format!("pool:{}", pool.id),
                                pool.name,
                                ProtocolKind::S3,
                                "storage-pool",
                                "",
                                AuthMethod::Password,
                            );
                            tab.bookmark = Some(synthetic);
                            tab.fs = Some(client as Arc<dyn RemoteFs>);
                            tab.session_lost = false;
                            tab.browser.set_folder(RemotePath::root(), entries, false);
                            if skipped.is_empty() {
                                tab.status_text = format!("Pool ready · {label}");
                            } else {
                                let names = skipped
                                    .iter()
                                    .map(|(n, _)| n.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                tab.status_text = format!(
                                    "Pool degraded · {label} ({ok_count} connected, {} skipped)",
                                    skipped.len()
                                );
                                app.show_toast(Toast::info(format!(
                                    "Skipped unavailable member(s): {names}"
                                )));
                            }
                        }
                        Err(err) => {
                            tab.status_text = format!("Pool failed: {err}");
                            app.show_toast(Toast::error(err.to_string()));
                        }
                    }
                }
                app.sync_queue_session();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_pool_group_mode(&mut self, mode: PoolEncryptionMode, cx: &mut Context<Self>) {
        self.bookmarks.config.pool_encryption.mode = mode;
        let _ = self.bookmarks.save();
        cx.notify();
    }

    pub(crate) fn save_pool_group_passphrase(&mut self, cx: &mut Context<Self>) {
        let Some(inp) = &self.pool_key_input else {
            return;
        };
        let raw = inp.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.show_toast(Toast::error("Enter a passphrase to save."));
            cx.notify();
            return;
        }
        match KeyringStore.set_secret(POOL_GROUP_KEYCHAIN_KEY, &SecretString::new(raw)) {
            Ok(()) => self.show_toast(Toast::success("Pool group passphrase saved to OS keychain")),
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn toggle_reveal_pool_group_key(&mut self, cx: &mut Context<Self>) {
        if self.pool_revealed_key.is_some() {
            self.pool_revealed_key = None;
            cx.notify();
            return;
        }
        if let Ok(Some(sec)) = KeyringStore.get_secret(POOL_GROUP_KEYCHAIN_KEY) {
            self.pool_reveal_gen = self.pool_reveal_gen.wrapping_add(1);
            let gen = self.pool_reveal_gen;
            self.pool_revealed_key = Some(sec);
            cx.spawn(async move |this, cx| {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.pool_reveal_gen == gen {
                        app.pool_revealed_key = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.show_toast(Toast::info("No pool group passphrase saved yet."));
        }
        cx.notify();
    }

    pub(crate) fn copy_pool_group_bundle(&mut self, cx: &mut Context<Self>) {
        let Ok(Some(key)) = KeyringStore.get_secret(POOL_GROUP_KEYCHAIN_KEY) else {
            self.show_toast(Toast::error("Save a pool group passphrase first."));
            cx.notify();
            return;
        };
        let bundle = PoolShareBundle {
            mode: self.bookmarks.config.pool_encryption.mode,
            key,
        };
        match bundle.encode() {
            Ok(encoded) => {
                cx.write_to_clipboard(ClipboardItem::new_string(encoded));
                self.show_toast(Toast::success("Copied pool unlock bundle to clipboard"));
            }
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn import_pool_group_bundle(&mut self, cx: &mut Context<Self>) {
        let raw = cx
            .read_from_clipboard()
            .and_then(|i| i.text())
            .unwrap_or_default();
        match PoolShareBundle::decode(&raw) {
            Ok(bundle) => {
                self.bookmarks.config.pool_encryption.mode = bundle.mode;
                let _ = self.bookmarks.save();
                let _ = KeyringStore.set_secret(POOL_GROUP_KEYCHAIN_KEY, &bundle.key);
                self.show_toast(Toast::success("Imported pool group encryption bundle"));
            }
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn refresh_pool_quota(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PoolManager(d)) = self.modal.as_mut() else {
            return;
        };
        let Some(id) = d.id.clone() else {
            self.show_toast(Toast::info("Save and open the pool first to inspect live quotas."));
            cx.notify();
            return;
        };
        let Some(client) = self.pool_clients.get(&id).cloned() else {
            self.show_toast(Toast::info("Open this pool from the sidebar to connect its members."));
            cx.notify();
            return;
        };
        d.loading_quota = true;
        let rt = self.runtime.handle().clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.quota_summary().await.map_err(|e| e.to_string()));
        });
        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.await else { return };
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::PoolManager(d)) = app.modal.as_mut() {
                    d.loading_quota = false;
                    match res {
                        Ok(sum) => d.quota = Some(sum),
                        Err(err) => app.show_toast(Toast::error(err)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn sync_pool_now(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PoolManager(d)) = self.modal.as_mut() else {
            return;
        };
        let Some(id) = d.id.clone() else {
            return;
        };
        let Some(client) = self.pool_clients.get(&id).cloned() else {
            self.show_toast(Toast::info("Open this pool from the sidebar to sync members."));
            cx.notify();
            return;
        };
        d.syncing = true;
        let rt = self.runtime.handle().clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let res = client.sync_all_members().await.map_err(|e| e.to_string());
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.await else { return };
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::PoolManager(d)) = app.modal.as_mut() {
                    d.syncing = false;
                    match res {
                        Ok(added) => {
                            d.last_sync_note = Some(format!("Imported {added} new file(s) to /Inbox"));
                            app.refresh_pool_quota(cx);
                        }
                        Err(err) => app.show_toast(Toast::error(err)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_pool_modal_view(
        &self,
        p: Palette,
        draft: &PoolDraft,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let name_input = self.pool_name_input.as_ref()?;
        let has_key = self.has_pool_group_key();
        let on_delete = draft
            .id
            .is_some()
            .then(|| on_view(cx, |this, _, cx| this.delete_pool_modal(cx)));
        Some(
            render_pool_modal(
                p,
                draft,
                name_input,
                &self.bookmarks.config.pool_encryption,
                has_key,
                self.bookmarks.config.reduce_motion,
                PoolModalCallbacks {
                    on_select_tab: on_view_arg(cx, |this, tab, _, cx| {
                        if let Some(ActiveModal::PoolManager(d)) = this.modal.as_mut() {
                            d.tab = tab;
                            cx.notify();
                        }
                    }),
                    on_routing: on_view_arg(cx, |this, policy, _, cx| {
                        if let Some(ActiveModal::PoolManager(d)) = this.modal.as_mut() {
                            d.routing = policy;
                            cx.notify();
                        }
                    }),
                    on_toggle_member: on_view_arg(cx, |this, id: String, _, cx| {
                        if let Some(ActiveModal::PoolManager(d)) = this.modal.as_mut() {
                            if let Some(m) = d.members.iter_mut().find(|x| x.bookmark_id == id) {
                                m.included = !m.included;
                            }
                            cx.notify();
                        }
                    }),
                    on_move_priority: on_view_arg(cx, |this, (id, delta): (String, i32), _, cx| {
                        if let Some(ActiveModal::PoolManager(d)) = this.modal.as_mut() {
                            if let Some(pos) = d.members.iter().position(|x| x.bookmark_id == id) {
                                let target = (pos as i32 + delta).clamp(0, (d.members.len() - 1) as i32) as usize;
                                d.members.swap(pos, target);
                                for (i, m) in d.members.iter_mut().enumerate() {
                                    m.priority = i as u32;
                                }
                            }
                            cx.notify();
                        }
                    }),
                    on_refresh_quota: on_view(cx, |this, _, cx| {
                        this.refresh_pool_quota(cx);
                    }),
                    on_sync_now: on_view(cx, |this, _, cx| {
                        this.sync_pool_now(cx);
                    }),
                    on_open_group_encryption: on_view(cx, |this, w, cx| {
                        let inp = create_input(w, cx, "Enter shared passphrase", "");
                        inp.update(cx, |s, cx| s.set_masked(true, w, cx));
                        this.pool_key_input = Some(inp);
                        this.open_settings_modal(SettingsTab::Security, cx);
                    }),
                    on_delete,
                    on_save: on_view(cx, |this, _, cx| this.save_pool_modal(cx)),
                    on_cancel: on_view(cx, |this, _, cx| {
                        this.modal = None;
                        this.pool_name_input = None;
                        cx.notify();
                    }),
                },
            )
            .into_any_element(),
        )
    }
}
