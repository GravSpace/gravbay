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

fn username_placeholder(kind: ProtocolKind) -> &'static str {
    match kind {
        ProtocolKind::GoogleDrive => "1234567890-xxx.apps.googleusercontent.com",
        _ => "deploy",
    }
}

fn base_path_placeholder(kind: ProtocolKind) -> &'static str {
    match kind {
        ProtocolKind::GoogleDrive => "gravbay (or / for My Drive)",
        ProtocolKind::Local => "~/Documents",
        _ => "/dav",
    }
}

impl GravbayApp {
    pub(crate) fn open_bookmark_form(
        &mut self,
        draft: BookmarkDraft,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let password = create_input(w, cx, "Stored in OS keychain", "");
        password.update(cx, |s, cx| s.set_masked(true, w, cx));
        let enc_passphrase = create_input(
            w,
            cx,
            if draft.id.is_some() && draft.encrypt_files {
                "Leave blank to keep saved passphrase"
            } else {
                "Enter encryption passphrase"
            },
            "",
        );
        enc_passphrase.update(cx, |s, cx| s.set_masked(true, w, cx));
        self.bm_inputs = Some(BookmarkFormInputs {
            name: create_input(w, cx, "Production server", &draft.name),
            group: create_input(w, cx, "Servers", &draft.group),
            host: create_input(w, cx, "example.com", &draft.host),
            port: create_input(w, cx, "22", &draft.port),
            username: create_input(w, cx, username_placeholder(draft.protocol), &draft.username),
            key_path: create_input(
                w,
                cx,
                if draft.protocol == ProtocolKind::Telegram {
                    "/path/to/storage-object/db/telegram.db"
                } else {
                    "~/.ssh/id_ed25519"
                },
                if draft.protocol == ProtocolKind::Telegram {
                    &draft.tg_db_path
                } else {
                    &draft.key_path
                },
            ),
            password,
            bucket: create_input(w, cx, "Leave blank for all buckets", &draft.bucket),
            region: create_input(w, cx, "us-east-1", &draft.region),
            endpoint: create_input(w, cx, "http://127.0.0.1:9000", &draft.endpoint),
            base_path: create_input(w, cx, base_path_placeholder(draft.protocol), &draft.base_path),
            api_id: create_input(w, cx, "1234567", &draft.api_id),
            chat_id: create_input(w, cx, "Auto (Gravbay Drive)", &draft.chat_id),
            enc_passphrase,
        });
        self.bm_advanced_open =
            crate::components::bookmark_advanced::has_active_advanced(&draft);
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
            if draft.protocol == ProtocolKind::Telegram {
                draft.tg_db_path = draft.key_path.clone();
            }
            draft.password = inputs.password.read(cx).value().to_string();
            draft.bucket = inputs.bucket.read(cx).value().to_string();
            draft.region = inputs.region.read(cx).value().to_string();
            draft.endpoint = inputs.endpoint.read(cx).value().to_string();
            draft.base_path = inputs.base_path.read(cx).value().to_string();
            draft.api_id = inputs.api_id.read(cx).value().to_string();
            draft.chat_id = inputs.chat_id.read(cx).value().to_string();
            draft.enc_passphrase = inputs.enc_passphrase.read(cx).value().to_string();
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
        let is_gravspace = draft.protocol == ProtocolKind::Telegram
            && draft.tg_format == gravbay_core::TelegramFormat::Gravspace;
        if is_gravspace && !draft.enc_passphrase.is_empty() {
            if let Err(err) = KeyringStore.set_secret(
                &bookmark.encryption_keychain_key(),
                &SecretString::new(draft.enc_passphrase.clone()),
            ) {
                self.show_toast(Toast::error(err.to_string()));
                cx.notify();
                return;
            }
        } else if draft.encrypt_files && draft.protocol != ProtocolKind::Local && !is_gravspace {
            let enc_key = bookmark.encryption_keychain_key();
            if !draft.enc_passphrase.is_empty() {
                if let Err(err) =
                    KeyringStore.set_secret(&enc_key, &SecretString::new(draft.enc_passphrase))
                {
                    self.show_toast(Toast::error(err.to_string()));
                    cx.notify();
                    return;
                }
            } else if !matches!(KeyringStore.get_secret(&enc_key), Ok(Some(s)) if !s.expose_secret().is_empty())
            {
                self.show_toast(Toast::error(
                    "Encryption passphrase is required when encryption is enabled.",
                ));
                cx.notify();
                return;
            }
        }
        if draft.protocol == ProtocolKind::GoogleDrive {
            if let Some(packed) = draft.gd_pending_token {
                if let Err(err) =
                    KeyringStore.set_secret(&bookmark.keychain_key(), &SecretString::new(packed))
                {
                    self.show_toast(Toast::error(err.to_string()));
                    cx.notify();
                    return;
                }
            }
        } else if !draft.password.is_empty() {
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
                let enc_pass = (bm.protocol == ProtocolKind::Telegram
                    && draft.encrypt_files
                    && !draft.enc_passphrase.is_empty())
                .then(|| SecretString::new(draft.enc_passphrase));
                spawn_test_connection(self, bm, secret, enc_pass, cx);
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
        let ssh_jump_options: Vec<(String, String)> = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .filter(|b| {
                b.protocol == ProtocolKind::Sftp && draft.id.as_deref() != Some(b.id.as_str())
            })
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect();
        Some(
            render_bookmark_modal(
                p,
                draft,
                inputs,
                &ssh_jump_options,
                self.bm_advanced_open,
                self.bookmarks.config.reduce_motion,
                BookmarkModalCallbacks {
                    on_protocol: on_view_arg(cx, |this, kind: ProtocolKind, w, cx| {
                        let port = kind.default_port().to_string();
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.protocol = kind;
                            d.port = port.clone();
                            d.test_state = TestConnState::Idle;
                        }
                        if let Some(inputs) = this.bm_inputs.as_mut() {
                            let cur_user = inputs.username.read(cx).value().to_string();
                            let cur_path = inputs.base_path.read(cx).value().to_string();
                            inputs.port.update(cx, |s, cx| s.set_value(port, w, cx));
                            inputs.username =
                                create_input(w, cx, username_placeholder(kind), &cur_user);
                            inputs.base_path =
                                create_input(w, cx, base_path_placeholder(kind), &cur_path);
                        }
                        cx.notify();
                    }),
                    on_preset: on_view_arg(
                        cx,
                        |this,
                         preset: crate::components::bookmark_proto_bar::ProviderPreset,
                         w,
                         cx| {
                            let (ep, region, path_style, base_path, use_tls, port) =
                                preset.defaults();
                            if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                                if d.protocol == ProtocolKind::S3 {
                                    d.force_path_style = path_style;
                                    d.region = region.to_string();
                                    d.endpoint = ep.to_string();
                                } else {
                                    d.use_tls = Some(use_tls);
                                    d.base_path = base_path.to_string();
                                    d.port = port.to_string();
                                    if !ep.is_empty() {
                                        d.host = ep.to_string();
                                    }
                                }
                                d.test_state = TestConnState::Idle;
                            }
                            if let Some(inputs) = this.bm_inputs.as_ref() {
                                if matches!(
                                    this.modal,
                                    Some(ActiveModal::BookmarkForm(ref d))
                                        if d.protocol == ProtocolKind::WebDav
                                ) {
                                    if !ep.is_empty() {
                                        inputs.host.update(cx, |s, cx| s.set_value(ep, w, cx));
                                    }
                                } else if !ep.is_empty() {
                                    inputs.endpoint.update(cx, |s, cx| s.set_value(ep, w, cx));
                                } else {
                                    inputs.endpoint.update(cx, |s, cx| s.set_value("", w, cx));
                                }
                                if !region.is_empty() {
                                    inputs
                                        .region
                                        .update(cx, |s, cx| s.set_value(region, w, cx));
                                }
                                if !base_path.is_empty() {
                                    inputs
                                        .base_path
                                        .update(cx, |s, cx| s.set_value(base_path, w, cx));
                                }
                                inputs.port.update(cx, |s, cx| s.set_value(port, w, cx));
                            }
                            cx.notify();
                        },
                    ),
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
                    on_tg_target: on_view_arg(cx, |this, target: gravbay_core::TelegramTarget, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.tg_target = target;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_tg_format: on_view_arg(cx, |this, fmt: gravbay_core::TelegramFormat, w, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.tg_format = fmt;
                            d.test_state = TestConnState::Idle;
                        }
                        if fmt == gravbay_core::TelegramFormat::Gravspace {
                            if let Some(inputs) = this.bm_inputs.as_mut() {
                                let cur = inputs.key_path.read(cx).value().to_string();
                                let val = if cur == "~/.ssh/id_ed25519" { "" } else { &cur };
                                inputs.key_path = create_input(
                                    w,
                                    cx,
                                    "/path/to/storage-object/db/telegram.db",
                                    val,
                                );
                            }
                        }
                        cx.notify();
                    }),
                    on_toggle_encrypt: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.encrypt_files = !d.encrypt_files;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_toggle_encrypt_generic: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.encrypt_files = !d.encrypt_files;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_toggle_advanced: on_view(cx, |this, _, cx| {
                        this.bm_advanced_open = !this.bm_advanced_open;
                        cx.notify();
                    }),
                    on_env_tag: on_view_arg(cx, |this, tag: Option<String>, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.env_tag = tag;
                            cx.notify();
                        }
                    }),
                    on_toggle_read_only: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.read_only = !d.read_only;
                            cx.notify();
                        }
                    }),
                    on_jump_bookmark: on_view_arg(cx, |this, jid: Option<String>, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.jump_bookmark_id = jid;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_toggle_topics: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.use_topics = !d.use_topics;
                            d.test_state = TestConnState::Idle;
                            cx.notify();
                        }
                    }),
                    on_import_bundle: on_view(cx, |this, w, cx| {
                        let raw = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .unwrap_or_default();
                        match gravbay_core::TelegramShareBundle::decode(&raw) {
                            Ok(bundle) => {
                                if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                                    d.tg_target = bundle.target;
                                    d.tg_format = bundle.format;
                                    d.tg_db_path =
                                        bundle.gravspace_db_path.clone().unwrap_or_default();
                                    d.chat_id = bundle.chat_id.clone().unwrap_or_default();
                                    d.encrypt_files = true;
                                    d.use_topics = bundle.use_topics;
                                    d.test_state = TestConnState::Idle;
                                }
                                if let Some(inputs) = &this.bm_inputs {
                                    let cid = bundle.chat_id.unwrap_or_default();
                                    let key = bundle.key.expose_secret().to_string();
                                    inputs.chat_id.update(cx, |s, cx| s.set_value(cid, w, cx));
                                    inputs
                                        .enc_passphrase
                                        .update(cx, |s, cx| s.set_value(key, w, cx));
                                    if let Some(dbp) = bundle.gravspace_db_path {
                                        inputs.key_path.update(cx, |s, cx| s.set_value(dbp, w, cx));
                                    }
                                }
                                this.show_toast(Toast::success(
                                    "Unlock bundle applied — add API credentials and save",
                                ));
                            }
                            Err(err) => this.show_toast(Toast::error(err.to_string())),
                        }
                        cx.notify();
                    }),
                    on_toggle_google_custom: on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::BookmarkForm(d)) = this.modal.as_mut() {
                            d.gd_use_custom_oauth = !d.gd_use_custom_oauth;
                            cx.notify();
                        }
                    }),
                    on_toggle_google_full_access: on_view(cx, |this, _, cx| {
                        let needs_reauth = if let Some(ActiveModal::BookmarkForm(d)) =
                            this.modal.as_mut()
                        {
                            d.gd_full_access = !d.gd_full_access;
                            d.gd_has_token
                        } else {
                            false
                        };
                        if needs_reauth {
                            this.show_toast(Toast::info(
                                "Access scope changed — click Re-authorize to apply",
                            ));
                        }
                        cx.notify();
                    }),
                    on_google_sign_in: on_view(cx, |this, _, cx| {
                        this.start_google_drive_signin(cx);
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
