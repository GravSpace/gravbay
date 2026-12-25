//! Bookmark modal lifecycle and submission extracted from `app_modals.rs`.

use gpui_kit::{AnyElement, Context, IntoElement, Window};
use gravbay_core::{CredentialStore, ProtocolKind, SecretString};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::{create_input, spawn_test_connection};
use crate::components::bookmark_modal::{
    render_bookmark_modal, BookmarkFormInputs, BookmarkModalCallbacks,
};
use crate::keyring_store::KeyringStore;
use crate::state::modal::TestConnState;
use crate::state::{ActiveModal, BookmarkDraft, Toast};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn open_bookmark_form(
        &mut self,
        draft: BookmarkDraft,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bm_inputs = Some(BookmarkFormInputs {
            name: create_input(w, cx, "Production server", &draft.name),
            group: create_input(w, cx, "Servers", &draft.group),
            host: create_input(w, cx, "example.com", &draft.host),
            port: create_input(w, cx, "22", &draft.port),
            username: create_input(w, cx, "deploy", &draft.username),
            key_path: create_input(w, cx, "~/.ssh/id_ed25519", &draft.key_path),
            password: create_input(w, cx, "Stored in OS keychain", ""),
            bucket: create_input(w, cx, "my-bucket", &draft.bucket),
            region: create_input(w, cx, "us-east-1", &draft.region),
            endpoint: create_input(w, cx, "http://127.0.0.1:9000", &draft.endpoint),
            base_path: create_input(w, cx, "/dav", &draft.base_path),
            api_id: create_input(w, cx, "1234567", &draft.api_id),
            chat_id: create_input(w, cx, "Auto (Gravbay Drive)", &draft.chat_id),
        });
        self.modal = Some(ActiveModal::BookmarkForm(draft));
        cx.notify();
    }

    pub(crate) fn draft_from_inputs(
        &self,
        base: &BookmarkDraft,
        cx: &Context<Self>,
    ) -> BookmarkDraft {
        let mut draft = base.clone();
        if let Some(inputs) = &self.bm_inputs {
            draft.name = inputs.name.read(cx).value().to_string();
            draft.group = inputs.group.read(cx).value().to_string();
            draft.host = inputs.host.read(cx).value().to_string();
            draft.port = inputs.port.read(cx).value().to_string();
            draft.username = inputs.username.read(cx).value().to_string();
            draft.key_path = inputs.key_path.read(cx).value().to_string();
            draft.password = inputs.password.read(cx).value().to_string();
            draft.bucket = inputs.bucket.read(cx).value().to_string();
            draft.region = inputs.region.read(cx).value().to_string();
            draft.endpoint = inputs.endpoint.read(cx).value().to_string();
            draft.base_path = inputs.base_path.read(cx).value().to_string();
            draft.api_id = inputs.api_id.read(cx).value().to_string();
            draft.chat_id = inputs.chat_id.read(cx).value().to_string();
        }
        draft
    }

    pub(crate) fn save_bookmark_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::BookmarkForm(base)) = self.modal.clone() else {
            return;
        };
        let draft = self.draft_from_inputs(&base, cx);
        let bookmark = match draft.to_bookmark() {
            Ok(bm) => bm,
            Err(msg) => {
                self.show_toast(Toast::error(msg));
                cx.notify();
                return;
            }
        };
        if !draft.password.is_empty() {
            if let Err(err) = KeyringStore
                .set_secret(&bookmark.keychain_key(), &SecretString::new(draft.password))
            {
                self.show_toast(Toast::error(err.to_string()));
                cx.notify();
                return;
            }
        }
        match self.bookmarks.upsert(bookmark) {
            Ok(()) => {
                self.modal = None;
                self.bm_inputs = None;
                self.show_toast(Toast::success("Bookmark saved"));
            }
            Err(err) => self.show_toast(Toast::error(err.to_string())),
        }
        cx.notify();
    }

    pub(crate) fn test_bookmark_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::BookmarkForm(base)) = self.modal.clone() else {
            return;
        };
        if matches!(base.test_state, TestConnState::Testing) {
            return;
        }
        let draft = self.draft_from_inputs(&base, cx);
        match draft.to_bookmark() {
            Ok(bm) => {
                if let Some(ActiveModal::BookmarkForm(d)) = self.modal.as_mut() {
                    d.test_state = TestConnState::Testing;
                }
                let secret =
                    (!draft.password.is_empty()).then(|| SecretString::new(draft.password));
                spawn_test_connection(self, bm, secret, cx);
            }
            Err(msg) => {
                if let Some(ActiveModal::BookmarkForm(d)) = self.modal.as_mut() {
                    d.test_state = TestConnState::Failed(msg.clone());
                }
                self.show_toast(Toast::error(msg));
                cx.notify();
            }
        }
    }

    pub(crate) fn render_bm_modal(
        &self,
        p: Palette,
        draft: &BookmarkDraft,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let inputs = self.bm_inputs.as_ref()?;
        Some(
            render_bookmark_modal(
                p,
                draft,
                inputs,
                self.bookmarks.config.reduce_motion,
                BookmarkModalCallbacks {
                    on_protocol: on_view_arg(cx, |this, kind: ProtocolKind, w, cx| {
                        let port = kind.default_port().to_string();
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.protocol = kind;
                            d.port = port.clone();
                            d.test_state = TestConnState::Idle;
                        }
                        if let Some(inputs) = &this.bm_inputs {
                            inputs.port.update(cx, |s, cx| s.set_value(port, w, cx));
                        }
                        cx.notify();
                    }),
                    on_auth_mode: on_view_arg(cx, |this, mode, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.auth_mode = mode;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_toggle_tls: on_view(cx, |this, w, cx| {
                        let mut new_port = None;
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            if d.protocol == ProtocolKind::Ftps {
                                d.implicit_tls = !d.implicit_tls;
                                new_port = Some(if d.implicit_tls { "990" } else { "21" });
                            } else {
                                let next = !d.use_tls.unwrap_or(true);
                                d.use_tls = Some(next);
                                new_port = Some(if next { "443" } else { "80" });
                            }
                        }
                        if let (Some(port), Some(inputs)) = (new_port, &this.bm_inputs) {
                            inputs.port.update(cx, |s, cx| s.set_value(port, w, cx));
                        }
                        cx.notify();
                    }),
                    on_toggle_path_style: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.force_path_style = !d.force_path_style;
                            cx.notify();
                        }
                    }),
                    on_test: on_view(cx, |this, _, cx| this.test_bookmark_modal(cx)),
                    on_save: on_view(cx, |this, _, cx| this.save_bookmark_modal(cx)),
                    on_cancel: on_view(cx, |this, _, cx| {
                        this.modal = None;
                        this.bm_inputs = None;
                        cx.notify();
                    }),
                },
            )
            .into_any_element(),
        )
    }
}
