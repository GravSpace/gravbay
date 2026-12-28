//! GPUI controller bridging `RemoteFs` member access RPCs to the Manage Access modal.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::InputState;
use gpui_kit::{AnyElement, AppContext, ClipboardItem, Context, IntoElement, Window};
use gravbay_core::{
    AuthMethod, Bookmark, CredentialStore, MemberRole, RemoteFs, SecretString,
    TelegramShareBundle, TelegramTarget,
};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::components::telegram_access_modal::{
    render_telegram_access_modal, TelegramAccessCallbacks,
};
use crate::keyring_store::KeyringStore;
use crate::state::telegram::TelegramAccessDraft;
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn open_telegram_access_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let Some(bm) = self.tabs.active().bookmark.clone() else {
            return;
        };
        self.open_telegram_access_with(bm, fs, window, cx);
    }

    pub(crate) fn open_telegram_access_for_bookmark(
        &mut self,
        bookmark_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .tabs
            .tabs()
            .iter()
            .find(|t| t.bookmark.as_ref().is_some_and(|b| b.id == bookmark_id))
            .and_then(|t| Some((t.bookmark.clone()?, t.fs.clone()?)));
        let Some((bm, fs)) = found else {
            self.show_toast(Toast::error("Connect this Telegram bookmark first."));
            cx.notify();
            return;
        };
        self.open_telegram_access_with(bm, fs, window, cx);
    }

    fn open_telegram_access_with(
        &mut self,
        bookmark: Bookmark,
        fs: Arc<dyn RemoteFs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (target, encrypt_files, use_topics) = match &bookmark.auth {
            AuthMethod::Telegram {
                target,
                encrypt_files,
                use_topics,
                ..
            } => (*target, *encrypt_files, *use_topics),
            _ => (TelegramTarget::Channel, false, false),
        };
        let key_missing = encrypt_files
            && !matches!(
                KeyringStore.get_secret(&bookmark.encryption_keychain_key()),
                Ok(Some(s)) if !s.expose_secret().is_empty()
            );
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("@username"));
        self.tg_access_input = Some(input);
        let mut draft = TelegramAccessDraft::new(
            bookmark.id,
            bookmark.name,
            target,
            encrypt_files,
            use_topics,
        );
        draft.key_missing = key_missing;
        self.modal = Some(ActiveModal::TelegramAccess(draft));
        self.spawn_access_reload(fs, cx);
        cx.notify();
    }

    fn active_access_bookmark(&self, bookmark_id: &str) -> Option<Bookmark> {
        self.tabs
            .tabs()
            .iter()
            .find_map(|t| t.bookmark.as_ref().filter(|b| b.id == bookmark_id).cloned())
            .or_else(|| {
                self.bookmarks
                    .config
                    .bookmarks
                    .iter()
                    .find(|b| b.id == bookmark_id)
                    .cloned()
            })
    }

    fn load_encryption_secret(&self, bookmark_id: &str) -> Option<SecretString> {
        let bm = self.active_access_bookmark(bookmark_id)?;
        match KeyringStore.get_secret(&bm.encryption_keychain_key()) {
            Ok(Some(s)) if !s.expose_secret().is_empty() => Some(s),
            _ => None,
        }
    }

    fn toggle_reveal_access_key(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() else {
            return;
        };
        if d.revealed_key.is_some() {
            d.hide_key();
            cx.notify();
            return;
        }
        let bm_id = d.bookmark_id.clone();
        let Some(secret) = self.load_encryption_secret(&bm_id) else {
            if let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() {
                d.key_missing = true;
            }
            self.show_toast(Toast::error("Unlock key is not saved on this device."));
            cx.notify();
            return;
        };
        let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() else {
            return;
        };
        d.key_missing = false;
        d.revealed_key = Some(secret);
        d.reveal_gen = d.reveal_gen.wrapping_add(1);
        let expected_gen = d.reveal_gen;
        cx.notify();

        let handle = self.runtime.handle().clone();
        let timer = handle.spawn(async {
            tokio::time::sleep(Duration::from_secs(15)).await;
        });
        cx.spawn(async move |this, cx| {
            let _ = timer.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::TelegramAccess(d)) = app.modal.as_mut() {
                    if d.reveal_gen == expected_gen {
                        d.hide_key();
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn copy_access_key(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_ref() else {
            return;
        };
        let bm_id = d.bookmark_id.clone();
        let Some(secret) = self.load_encryption_secret(&bm_id) else {
            if let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() {
                d.key_missing = true;
            }
            self.show_toast(Toast::error("Unlock key is not saved on this device."));
            cx.notify();
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(secret.expose_secret().to_string()));
        self.show_toast(Toast::success("Unlock key copied — share securely"));
        cx.notify();
    }

    fn copy_access_bundle(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_ref() else {
            return;
        };
        let bm_id = d.bookmark_id.clone();
        let target = d.target;
        let use_topics = d.use_topics;
        let chat_id = d
            .snapshot
            .as_ref()
            .and_then(|s| s.summary.target_id.clone());
        let Some(secret) = self.load_encryption_secret(&bm_id) else {
            if let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() {
                d.key_missing = true;
            }
            self.show_toast(Toast::error("Unlock key is not saved on this device."));
            cx.notify();
            return;
        };
        let (format, gravspace_db_path) = self
            .active_access_bookmark(&bm_id)
            .map(|bm| match bm.auth {
                AuthMethod::Telegram {
                    format,
                    gravspace_db_path,
                    ..
                } => (
                    format,
                    gravspace_db_path.map(|p| p.display().to_string()),
                ),
                _ => (gravbay_core::TelegramFormat::Gravbay, None),
            })
            .unwrap_or((gravbay_core::TelegramFormat::Gravbay, None));
        let bundle = TelegramShareBundle {
            target,
            chat_id,
            use_topics,
            format,
            gravspace_db_path,
            key: secret,
        };
        match bundle.encode() {
            Ok(encoded) => {
                cx.write_to_clipboard(ClipboardItem::new_string(encoded));
                self.show_toast(Toast::success(
                    "Share bundle copied — send via Secret Chat or password manager",
                ));
            }
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    fn active_access_fs(&self, bookmark_id: &str) -> Option<Arc<dyn RemoteFs>> {
        self.tabs
            .tabs()
            .iter()
            .find(|t| t.bookmark.as_ref().is_some_and(|b| b.id == bookmark_id))
            .and_then(|t| t.fs.clone())
    }

    fn spawn_access_reload(&mut self, fs: Arc<dyn RemoteFs>, cx: &mut Context<Self>) {
        if let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() {
            d.loading = true;
            d.error = None;
        }
        let handle = self.runtime.handle().clone();
        let task = handle.spawn(async move { fs.load_access_snapshot().await });
        cx.spawn(async move |this, cx| {
            let res = task
                .await
                .map_err(|e| gravbay_core::CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::TelegramAccess(d)) = app.modal.as_mut() {
                    d.loading = false;
                    d.busy = false;
                    match res {
                        Ok(snap) => d.snapshot = Some(snap),
                        Err(err) => d.error = Some(err.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn run_access_action<F, Fut>(
        &mut self,
        success_msg: &'static str,
        cx: &mut Context<Self>,
        op: F,
    ) where
        F: FnOnce(Arc<dyn RemoteFs>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = gravbay_core::CoreResult<()>> + Send + 'static,
    {
        let Some(ActiveModal::TelegramAccess(draft)) = self.modal.as_mut() else {
            return;
        };
        let bm_id = draft.bookmark_id.clone();
        draft.busy = true;
        draft.error = None;
        let Some(fs) = self.active_access_fs(&bm_id) else {
            if let Some(ActiveModal::TelegramAccess(d)) = self.modal.as_mut() {
                d.busy = false;
                d.error = Some("Telegram session is disconnected.".to_string());
            }
            cx.notify();
            return;
        };
        let fs_reload = fs.clone();
        let handle = self.runtime.handle().clone();
        let task = handle.spawn(async move { op(fs).await });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = task
                .await
                .map_err(|e| gravbay_core::CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(()) => {
                        app.show_toast(Toast::success(success_msg));
                        app.spawn_access_reload(fs_reload, cx);
                    }
                    Err(err) => {
                        if let Some(ActiveModal::TelegramAccess(d)) = app.modal.as_mut() {
                            d.busy = false;
                            d.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_tg_access_modal(
        &self,
        p: Palette,
        draft: &TelegramAccessDraft,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let input = self.tg_access_input.as_ref()?;
        let bm_id = draft.bookmark_id.clone();
        let bm_id_ref = bm_id.clone();
        let input_clear = input.clone();
        Some(
            render_telegram_access_modal(
                p,
                draft,
                input,
                self.bookmarks.config.reduce_motion,
                TelegramAccessCallbacks {
                    on_close: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::TelegramAccess(d)) = this.modal.as_mut() {
                            d.hide_key();
                        }
                        this.modal = None;
                        this.tg_access_input = None;
                        cx.notify();
                    }),
                    on_refresh: on_view(cx, move |this, _, cx| {
                        if let Some(fs) = this.active_access_fs(&bm_id_ref) {
                            this.spawn_access_reload(fs, cx);
                            cx.notify();
                        }
                    }),
                    on_copy_id: on_view_arg(cx, |this, id: String, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                        this.show_toast(Toast::success(format!("Copied ID {id}")));
                        cx.notify();
                    }),
                    on_create_invite: on_view(cx, |this, _, cx| {
                        this.run_access_action("Invite link created", cx, |fs| async move {
                            let _ = fs.create_invite_link(None).await?;
                            Ok(())
                        });
                    }),
                    on_copy_invite: on_view_arg(cx, |this, link: String, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(link));
                        this.show_toast(Toast::success("Invite link copied"));
                        cx.notify();
                    }),
                    on_revoke_invite: on_view_arg(cx, |this, link: String, _, cx| {
                        this.run_access_action("Invite link revoked", cx, move |fs| async move {
                            fs.revoke_invite_link(&link).await
                        });
                    }),
                    on_invite_username: on_view(cx, move |this, w, cx| {
                        let username = input_clear.read(cx).value().to_string();
                        if username.trim().is_empty() {
                            return;
                        }
                        input_clear.update(cx, |s, cx| s.set_value("", w, cx));
                        this.run_access_action("Member invited", cx, move |fs| async move {
                            fs.invite_member(&username).await
                        });
                    }),
                    on_set_role: on_view_arg(
                        cx,
                        |this, (uid, hash, role): (i64, Option<i64>, MemberRole), _, cx| {
                            let msg = if role == MemberRole::Contributor {
                                "Upload permission granted"
                            } else {
                                "Member set to read-only"
                            };
                            this.run_access_action(msg, cx, move |fs| async move {
                                fs.set_member_role(uid, hash, role).await
                            });
                        },
                    ),
                    on_toggle_default_upload: on_view_arg(cx, |this, allow: bool, _, cx| {
                        let msg = if allow {
                            "Default member upload enabled"
                        } else {
                            "Default member permission set to read-only"
                        };
                        this.run_access_action(msg, cx, move |fs| async move {
                            fs.set_default_upload(allow).await
                        });
                    }),
                    on_compact_index: on_view(cx, |this, _, cx| {
                        this.run_access_action("Index compacted to snapshot", cx, |fs| async move {
                            fs.compact_index().await
                        });
                    }),
                    on_rebuild_index: on_view(cx, |this, _, cx| {
                        this.run_access_action("Index rebuilt from captions", cx, |fs| async move {
                            fs.rebuild_index_from_captions().await
                        });
                    }),
                    on_toggle_reveal_key: on_view(cx, |this, _, cx| {
                        this.toggle_reveal_access_key(cx);
                    }),
                    on_copy_key: on_view(cx, |this, _, cx| {
                        this.copy_access_key(cx);
                    }),
                    on_copy_bundle: on_view(cx, |this, _, cx| {
                        this.copy_access_bundle(cx);
                    }),
                },
            )
            .into_any_element(),
        )
    }
}
