//! GPUI controller bridging `TelegramAuthSession` to the Telegram login modal.

use std::sync::Arc;

use gpui_kit::{AnyElement, Context, IntoElement, Window};
use gravbay_core::{AuthMethod, Bookmark, CoreError, CredentialStore};
use gravbay_protocols::telegram::TelegramAuthSession;
use tokio::sync::Mutex;

use crate::app::{on_view, GravbayApp};
use crate::app_ops::{create_focused_input, create_input, spawn_connect};
use crate::components::telegram_login_modal::{render_telegram_login_modal, TelegramLoginInputs};
use crate::keyring_store::KeyringStore;
use crate::state::telegram::{TelegramAuthDraft, TelegramAuthStep};
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

/// Active Telegram auth session stored while the user completes Phone -> OTP -> 2FA.
pub(crate) struct ActiveTelegramAuth {
    pub(crate) inputs: TelegramLoginInputs,
    pub(crate) session: Option<Arc<Mutex<Option<TelegramAuthSession>>>>,
}

impl GravbayApp {
    pub(crate) fn open_telegram_login(&mut self, bookmark: Bookmark, cx: &mut Context<Self>) {
        self.modal = Some(ActiveModal::TelegramLogin(TelegramAuthDraft::new(bookmark)));
        self.tg_auth = None;
        cx.notify();
    }

    pub(crate) fn ensure_tg_inputs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tg_auth.is_some() {
            return;
        }
        let password = create_input(w, cx, "2FA cloud password", "");
        password.update(cx, |s, cx| s.set_masked(true, w, cx));
        let inputs = TelegramLoginInputs {
            phone: create_focused_input(w, cx, "+628123456789", ""),
            code: create_input(w, cx, "12345", ""),
            password,
        };
        self.tg_auth = Some(ActiveTelegramAuth {
            inputs,
            session: None,
        });
    }

    pub(crate) fn cancel_telegram_login(&mut self, cx: &mut Context<Self>) {
        if let Some(auth) = self.tg_auth.take() {
            if let Some(slot) = auth.session {
                self.runtime.handle().spawn(async move {
                    if let Some(sess) = slot.lock().await.take() {
                        sess.close();
                    }
                });
            }
        }
        self.modal = None;
        cx.notify();
    }

    pub(crate) fn submit_telegram_login(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::TelegramLogin(mut draft)) = self.modal.clone() else {
            return;
        };
        if draft.busy {
            return;
        }
        let Some(auth) = self.tg_auth.as_mut() else {
            return;
        };
        let step = draft.step;
        let phone = auth.inputs.phone.read(cx).value().to_string();
        let code = auth.inputs.code.read(cx).value().to_string();
        let password = auth.inputs.password.read(cx).value().to_string();
        let existing_slot = auth.session.clone();
        draft.busy = true;
        draft.error = None;
        self.modal = Some(ActiveModal::TelegramLogin(draft.clone()));
        cx.notify();

        let rt = self.runtime.handle().clone();
        let bookmark = draft.bookmark.clone();
        cx.spawn(async move |this, cx| {
            let outcome = match step {
                TelegramAuthStep::Phone => {
                    let bm = bookmark.clone();
                    let ph = phone.clone();
                    rt.spawn(async move {
                        let AuthMethod::Telegram { api_id, .. } = bm.auth else {
                            return Err(CoreError::AuthFailed {
                                target: bm.name,
                                reason: "missing Telegram API ID".to_string(),
                            });
                        };
                        let api_hash = KeyringStore
                            .get_secret(&bm.keychain_key())?
                            .map(|s| s.expose_secret().to_string())
                            .filter(|s| !s.trim().is_empty())
                            .ok_or_else(|| CoreError::AuthFailed {
                                target: bm.name.clone(),
                                reason: "API Hash missing in OS keychain".to_string(),
                            })?;
                        let mut sess = TelegramAuthSession::start(&bm.id, api_id, api_hash)?;
                        sess.request_code(&ph).await?;
                        Ok::<_, CoreError>(Arc::new(Mutex::new(Some(sess))))
                    })
                    .await
                    .map_err(|e| CoreError::Connection {
                        message: e.to_string(),
                    })
                    .and_then(|r| r)
                    .map(|slot| (Some(slot), TelegramAuthStep::Code, false))
                }
                TelegramAuthStep::Code => {
                    let Some(slot) = existing_slot else {
                        return;
                    };
                    let slot_c = Arc::clone(&slot);
                    rt.spawn(async move {
                        let mut guard = slot_c.lock().await;
                        let Some(sess) = guard.as_mut() else {
                            return Err(CoreError::Connection {
                                message: "Telegram auth session closed".to_string(),
                            });
                        };
                        sess.submit_code(&code).await
                    })
                    .await
                    .map_err(|e| CoreError::Connection {
                        message: e.to_string(),
                    })
                    .and_then(|r| r)
                    .map(|done| {
                        let next = if done {
                            TelegramAuthStep::Code
                        } else {
                            TelegramAuthStep::Password2Fa
                        };
                        (Some(slot), next, done)
                    })
                }
                TelegramAuthStep::Password2Fa => {
                    let Some(slot) = existing_slot else {
                        return;
                    };
                    let slot_c = Arc::clone(&slot);
                    rt.spawn(async move {
                        let mut guard = slot_c.lock().await;
                        let Some(sess) = guard.as_mut() else {
                            return Err(CoreError::Connection {
                                message: "Telegram auth session closed".to_string(),
                            });
                        };
                        sess.submit_password(&password).await
                    })
                    .await
                    .map_err(|e| CoreError::Connection {
                        message: e.to_string(),
                    })
                    .and_then(|r| r)
                    .map(|()| (Some(slot), TelegramAuthStep::Password2Fa, true))
                }
            };

            let _ = this.update(cx, |app, cx| match outcome {
                Ok((slot, next_step, finished)) => {
                    if let Some(auth) = app.tg_auth.as_mut() {
                        auth.session = slot;
                    }
                    if finished {
                        let bm = bookmark;
                        app.cancel_telegram_login(cx);
                        app.show_toast(Toast::success("Telegram signed in"));
                        spawn_connect(app, bm, cx);
                        return;
                    }
                    if let Some(ActiveModal::TelegramLogin(d)) = app.modal.as_mut() {
                        d.busy = false;
                        d.step = next_step;
                        d.error = None;
                    }
                    cx.notify();
                }
                Err(err) => {
                    if let Some(ActiveModal::TelegramLogin(d)) = app.modal.as_mut() {
                        d.busy = false;
                        d.error = Some(err.to_string());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_tg_login_modal(
        &self,
        p: Palette,
        draft: &TelegramAuthDraft,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let auth = self.tg_auth.as_ref()?;
        Some(
            render_telegram_login_modal(
                p,
                draft,
                &auth.inputs,
                self.bookmarks.config.reduce_motion,
                on_view(cx, |this, _, cx| this.submit_telegram_login(cx)),
                on_view(cx, |this, _, cx| this.cancel_telegram_login(cx)),
            )
            .into_any_element(),
        )
    }
}
