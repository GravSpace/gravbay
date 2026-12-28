//! Controller helpers for the Settings / Preferences modal, known_hosts, and bookmark JSON backup.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::{AnyElement, Context, IntoElement, PathPromptOptions};
use gravbay_core::{Bookmark, BookmarkGroup, HostKeyStore};
use serde::{Deserialize, Serialize};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::components::settings_modal::{render_settings_modal, SettingsModalCallbacks};
use crate::state::modal::SettingsTab;
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

/// Non-secret bookmark backup document (zero passwords, zero keys).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct BookmarkExport {
    version: u32,
    groups: Vec<BookmarkGroup>,
    bookmarks: Vec<Bookmark>,
}

impl GravbayApp {
    pub(crate) fn open_settings_modal(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.modal = Some(ActiveModal::Settings { tab });
        cx.notify();
    }

    pub(crate) fn render_settings_modal_view(
        &self,
        p: Palette,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let known_hosts = self
            .host_keys
            .try_lock()
            .map(|s| s.entries())
            .unwrap_or_default();
        let pool_enc_card = crate::components::settings_pool_encryption::render_pool_encryption_card(
            p,
            crate::components::settings_pool_encryption::PoolEncryptionCardProps {
                settings: &self.bookmarks.config.pool_encryption,
                has_saved_key: self.has_pool_group_key(),
                revealed_key: self
                    .pool_revealed_key
                    .as_ref()
                    .map(gravbay_core::SecretString::expose_secret),
                key_input: self.pool_key_input.as_ref(),
            },
            crate::components::settings_pool_encryption::PoolEncryptionCallbacks {
                on_mode: on_view_arg(cx, |this, mode, _, cx| {
                    this.set_pool_group_mode(mode, cx);
                }),
                on_toggle_skip_member_enc: on_view(cx, |this, _, cx| {
                    let next = !this.bookmarks.config.pool_encryption.skip_if_member_encrypted;
                    this.bookmarks.config.pool_encryption.skip_if_member_encrypted = next;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_save_passphrase: on_view(cx, |this, _, cx| {
                    this.save_pool_group_passphrase(cx);
                }),
                on_toggle_reveal: on_view(cx, |this, _, cx| {
                    this.toggle_reveal_pool_group_key(cx);
                }),
                on_copy_bundle: on_view(cx, |this, _, cx| {
                    this.copy_pool_group_bundle(cx);
                }),
                on_import_bundle: on_view(cx, |this, _, cx| {
                    this.import_pool_group_bundle(cx);
                }),
            },
        )
        .into_any_element();
        render_settings_modal(
            p,
            &self.bookmarks.config,
            tab,
            &known_hosts,
            pool_enc_card,
            SettingsModalCallbacks {
                on_select_tab: on_view_arg(cx, |this, next, w, cx| {
                    if next == SettingsTab::Security && this.pool_key_input.is_none() {
                        let inp = crate::app_ops::create_input(
                            w,
                            cx,
                            "Enter shared Pool Group passphrase",
                            "",
                        );
                        inp.update(cx, |s, cx| s.set_masked(true, w, cx));
                        this.pool_key_input = Some(inp);
                    }
                    this.modal = Some(ActiveModal::Settings { tab: next });
                    cx.notify();
                }),
                on_theme: on_view_arg(cx, |this, mode, _, cx| {
                    this.bookmarks.config.theme = mode;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_density: on_view_arg(cx, |this, density, _, cx| {
                    this.bookmarks.config.row_density = density;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_toggle_hidden: on_view(cx, |this, _, cx| {
                    let next = !this.bookmarks.config.show_hidden_files;
                    this.bookmarks.config.show_hidden_files = next;
                    this.tabs.active_mut().browser.show_hidden = next;
                    this.tabs.active_mut().browser.recompute_visible();
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_toggle_motion: on_view(cx, |this, _, cx| {
                    this.toggle_reduce_motion(cx);
                    cx.notify();
                }),
                on_toggle_auto_updates: on_view(cx, |this, _, cx| {
                    let next = !this.bookmarks.config.auto_check_updates;
                    this.bookmarks.config.auto_check_updates = next;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_check_updates: on_view(cx, |this, _, cx| {
                    this.check_updates_manual(cx);
                }),
                on_concurrency: on_view_arg(cx, |this, n: usize, _, cx| {
                    let clamped = n.clamp(1, 16);
                    this.bookmarks.config.max_concurrent_transfers = clamped;
                    this.transfer_queue.set_max_concurrent(clamped);
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_bandwidth_limit: on_view_arg(cx, |this, kbps: Option<u64>, _, cx| {
                    this.set_bandwidth_limit_kbps(kbps, cx);
                }),
                on_conflict_rule: on_view_arg(cx, |this, rule, _, cx| {
                    this.bookmarks.config.default_conflict_rule = rule;
                    this.transfer_queue.set_default_conflict_rule(rule);
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_toggle_notify: on_view(cx, |this, _, cx| {
                    let next = !this.bookmarks.config.notify_on_complete;
                    this.bookmarks.config.notify_on_complete = next;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_toggle_verify_sha256: on_view(cx, |this, _, cx| {
                    let next = !this.bookmarks.config.verify_sha256;
                    this.bookmarks.config.verify_sha256 = next;
                    let _ = this.bookmarks.save();
                    cx.notify();
                }),
                on_remove_host: on_view_arg(cx, |this, endpoint: String, _, cx| {
                    this.remove_known_host(&endpoint, cx);
                }),
                on_export_bookmarks: on_view(cx, |this, _, cx| {
                    this.export_bookmarks_json(cx);
                }),
                on_export_encrypted_bookmarks: on_view(cx, |this, w, cx| {
                    this.prompt_export_gbe_passphrase(w, cx);
                }),
                on_import_bookmarks: on_view(cx, |this, _, cx| {
                    this.import_bookmarks_json(cx);
                }),
                on_import_foreign_bookmarks: on_view(cx, |this, _, cx| {
                    this.import_foreign_bookmarks_dialog(cx);
                }),
                on_close: on_view(cx, |this, _, cx| {
                    this.modal = None;
                    cx.notify();
                }),
            },
        )
        .into_any_element()
    }

    fn remove_known_host(&mut self, endpoint: &str, cx: &mut Context<Self>) {
        let removed = if let Ok(mut store) = self.host_keys.try_lock() {
            let ok = store.remove(endpoint);
            if ok {
                if let Ok(path) = HostKeyStore::default_path() {
                    let _ = store.save_to(&path);
                }
            }
            ok
        } else {
            false
        };
        if removed {
            self.show_toast(Toast::info(format!("Removed trusted host {endpoint}")));
        }
        cx.notify();
    }

    fn export_bookmarks_json(&mut self, cx: &mut Context<Self>) {
        let start = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&start, Some("gravbay-bookmarks.json"));
        let doc = BookmarkExport {
            version: 1,
            groups: self.bookmarks.config.groups.clone(),
            bookmarks: self.bookmarks.config.bookmarks.clone(),
        };
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                return;
            };
            let count = doc.bookmarks.len();
            let res = rt
                .spawn_blocking(move || {
                    serde_json::to_string_pretty(&doc)
                        .map_err(|e| format!("serialize failed: {e}"))
                        .and_then(|s| {
                            std::fs::write(&path, s).map_err(|e| format!("write failed: {e}"))
                        })
                })
                .await
                .unwrap_or_else(|e| Err(format!("export task failed: {e}")));
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(()) => app.show_toast(Toast::success(format!(
                        "Exported {count} bookmark(s)"
                    ))),
                    Err(err) => app.show_toast(Toast::error(err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_bookmarks_json(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select Gravbay bookmarks backup (.json or .gbe)".into()),
        });
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path_read = path.clone();
            let bytes = match rt.spawn_blocking(move || std::fs::read(&path_read)).await {
                Ok(Ok(b)) => b,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.show_toast(Toast::error(format!("read failed: {e}")));
                        cx.notify();
                    });
                    return;
                }
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.show_toast(Toast::error(format!("import task failed: {e}")));
                        cx.notify();
                    });
                    return;
                }
            };
            if gravbay_protocols::bookmark_io::is_gbe1_backup(&bytes) {
                let _ = this.update_in(cx, |app, w, cx| {
                    app.open_prompt(
                        crate::state::ActiveModal::TextPrompt {
                            kind: crate::state::TextPromptKind::ImportGbePassphrase { path },
                        },
                        "Enter backup passphrase",
                        "",
                        w,
                        cx,
                    );
                });
                return;
            }
            let parsed = Self::decode_backup_bytes(&bytes, None).map(|doc| BookmarkExport {
                version: doc.version,
                groups: doc.groups,
                bookmarks: doc.bookmarks,
            });
            let _ = this.update(cx, |app, cx| {
                match parsed {
                    Ok(doc) => {
                        let added = app.merge_imported_bookmarks(doc);
                        let _ = app.bookmarks.save();
                        app.show_toast(Toast::success(format!("Imported {added} new bookmark(s)")));
                    }
                    Err(err) => app.show_toast(Toast::error(err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn merge_imported_bookmarks(&mut self, doc: BookmarkExport) -> usize {
        let mut group_names: HashSet<String> = self
            .bookmarks
            .config
            .groups
            .iter()
            .map(|g| g.name.clone())
            .collect();
        for g in doc.groups {
            if group_names.insert(g.name.clone()) {
                self.bookmarks.config.groups.push(g);
            }
        }
        let mut bm_ids: HashSet<String> = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .map(|b| b.id.clone())
            .collect();
        let mut added = 0usize;
        for b in doc.bookmarks {
            if bm_ids.insert(b.id.clone()) {
                self.bookmarks.config.bookmarks.push(b);
                added += 1;
            }
        }
        added
    }
}
