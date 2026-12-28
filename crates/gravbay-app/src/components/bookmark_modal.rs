//! Bookmark creation/editing modal supporting SFTP, FTP, FTPS, WebDAV, and S3.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::ProtocolKind;

use crate::components::bookmark_proto_bar::{
    render_protocol_selector, render_provider_presets, ProviderPreset,
};
use crate::components::chrome_ui::m3_tooltip_owned;
use crate::components::modal_ui::{
    checkbox_card, dialog_btn, field_row, label_text, modal_shell, modal_shell_svg,
    password_field_row, segmented_item, segmented_track, ModalHeader,
};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, protocol_icon, TELEGRAM_ICON_PATH};
use crate::motion::animate_spin_icon;
use crate::state::modal::TestConnState;
use crate::state::BookmarkDraft;
use crate::theme::Palette;

/// Input entities bound to the bookmark form modal.
pub struct BookmarkFormInputs {
    pub name: Entity<InputState>,
    pub group: Entity<InputState>,
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub username: Entity<InputState>,
    pub key_path: Entity<InputState>,
    pub password: Entity<InputState>,
    pub bucket: Entity<InputState>,
    pub region: Entity<InputState>,
    pub endpoint: Entity<InputState>,
    pub base_path: Entity<InputState>,
    pub api_id: Entity<InputState>,
    pub chat_id: Entity<InputState>,
    pub enc_passphrase: Entity<InputState>,
}

/// Actions emitted by the bookmark modal.
pub struct BookmarkModalCallbacks {
    pub on_protocol: ArgCallback<ProtocolKind>,
    pub on_preset: ArgCallback<ProviderPreset>,
    pub on_auth_mode: ArgCallback<&'static str>,
    pub on_toggle_tls: UiCallback,
    pub on_toggle_path_style: UiCallback,
    pub on_tg_target: ArgCallback<gravbay_core::TelegramTarget>,
    pub on_tg_format: ArgCallback<gravbay_core::TelegramFormat>,
    pub on_toggle_encrypt: UiCallback,
    pub on_toggle_encrypt_generic: UiCallback,
    pub on_toggle_topics: UiCallback,
    pub on_toggle_advanced: UiCallback,
    pub on_env_tag: ArgCallback<Option<String>>,
    pub on_toggle_read_only: UiCallback,
    pub on_jump_bookmark: ArgCallback<Option<String>>,
    pub on_import_bundle: UiCallback,
    pub on_toggle_google_custom: UiCallback,
    pub on_toggle_google_full_access: UiCallback,
    pub on_google_sign_in: UiCallback,
    pub on_test: UiCallback,
    pub on_save: UiCallback,
    pub on_cancel: UiCallback,
}

/// Render the centered bookmark editor dialog with grouped protocol selector and presets.
pub fn render_bookmark_modal(
    p: Palette,
    draft: &BookmarkDraft,
    inputs: &BookmarkFormInputs,
    ssh_jump_options: &[(String, String)],
    advanced_open: bool,
    reduce_motion: bool,
    cb: BookmarkModalCallbacks,
) -> impl IntoElement {
    let mut form = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(render_protocol_selector(p, draft.protocol, cb.on_protocol))
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(div().flex_1().child(field_row(p, "Name", &inputs.name)))
                .child(
                    div()
                        .w(px(150.0))
                        .child(field_row(p, "Group", &inputs.group)),
                ),
        );

    form = match draft.protocol {
        ProtocolKind::Telegram => form.child(
            crate::components::bookmark_telegram_fields::render_telegram_fields(
                p,
                &inputs.api_id,
                &inputs.password,
                draft.tg_target,
                draft.tg_format,
                &inputs.chat_id,
                &inputs.key_path,
                draft.encrypt_files,
                draft.use_topics,
                &inputs.enc_passphrase,
                cb.on_tg_target,
                cb.on_tg_format,
                cb.on_toggle_encrypt,
                cb.on_toggle_topics,
                cb.on_import_bundle,
            ),
        ),
        ProtocolKind::GoogleDrive => form.child(
            crate::components::bookmark_gdrive_fields::render_google_drive_fields(
                p,
                &inputs.username,
                &inputs.password,
                &inputs.base_path,
                gravbay_protocols::googledrive::has_builtin_oauth_client(),
                draft.gd_use_custom_oauth,
                draft.gd_full_access,
                draft.gd_signing_in,
                draft.gd_has_token,
                cb.on_toggle_google_custom,
                cb.on_toggle_google_full_access,
                cb.on_google_sign_in,
            ),
        ),
        ProtocolKind::Local => form.child(field_row(
            p,
            "Local folder path (blank = home directory)",
            &inputs.base_path,
        )),
        ProtocolKind::S3 => form
            .child(render_provider_presets(p, ProtocolKind::S3, cb.on_preset))
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .child(div().flex_1().child(field_row(
                        p,
                        "Bucket (blank = all buckets)",
                        &inputs.bucket,
                    )))
                    .child(
                        div()
                            .w(px(150.0))
                            .child(field_row(p, "Region", &inputs.region)),
                    ),
            )
            .child(field_row(
                p,
                "Endpoint URL (optional, e.g. MinIO / R2)",
                &inputs.endpoint,
            ))
            .child(field_row(p, "Access Key ID", &inputs.username))
            .child(password_field_row(
                p,
                "Secret Access Key (OS keychain)",
                &inputs.password,
            ))
            .child(checkbox_card(
                p,
                "bm-path-style",
                "Path-style addressing (MinIO)",
                draft.force_path_style,
                cb.on_toggle_path_style,
            )),
        ProtocolKind::WebDav => form
            .child(render_provider_presets(
                p,
                ProtocolKind::WebDav,
                cb.on_preset,
            ))
            .child(host_port_row(p, &inputs.host, &inputs.port))
            .child(field_row(p, "Base path (optional)", &inputs.base_path))
            .child(field_row(p, "Username", &inputs.username))
            .child(password_field_row(
                p,
                "Password (OS keychain)",
                &inputs.password,
            ))
            .child(checkbox_card(
                p,
                "bm-tls",
                "Use HTTPS (TLS)",
                draft.use_tls.unwrap_or(true),
                cb.on_toggle_tls,
            )),
        ProtocolKind::Ftp | ProtocolKind::Ftps => {
            let mut f = form
                .child(host_port_row(p, &inputs.host, &inputs.port))
                .child(field_row(p, "Username", &inputs.username))
                .child(password_field_row(
                    p,
                    "Password (OS keychain)",
                    &inputs.password,
                ));
            if draft.protocol == ProtocolKind::Ftps {
                f = f.child(checkbox_card(
                    p,
                    "bm-tls",
                    "Implicit TLS (port 990)",
                    draft.implicit_tls,
                    cb.on_toggle_tls,
                ));
            }
            f
        }
        ProtocolKind::Sftp => {
            let auth_cb = std::rc::Rc::new(cb.on_auth_mode);
            let make_auth = |id: &'static str, label: &'static str, mode: &'static str| {
                let cb_c = auth_cb.clone();
                segmented_item(p, id, label, draft.auth_mode == mode, move |w, cx| {
                    cb_c(mode, w, cx)
                })
            };
            let mut f = form
                .child(host_port_row(p, &inputs.host, &inputs.port))
                .child(field_row(p, "Username", &inputs.username))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(label_text(p, "Authentication"))
                        .child(segmented_track(
                            p,
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(make_auth("auth-pw", "Password", "password"))
                                .child(make_auth("auth-key", "SSH Key", "ssh_key"))
                                .child(make_auth("auth-agent", "SSH Agent", "ssh_agent")),
                        )),
                );
            if draft.auth_mode == "password" {
                f = f.child(password_field_row(
                    p,
                    "Password (OS keychain)",
                    &inputs.password,
                ));
            } else if draft.auth_mode == "ssh_key" {
                f = f
                    .child(field_row(p, "Private key path", &inputs.key_path))
                    .child(password_field_row(
                        p,
                        "Passphrase (optional, OS keychain)",
                        &inputs.password,
                    ));
            }
            f
        }
    };
    let form = form.child(
        crate::components::bookmark_advanced::render_bookmark_advanced(
            p,
            draft,
            advanced_open,
            &inputs.enc_passphrase,
            ssh_jump_options,
            crate::components::bookmark_advanced::BookmarkAdvancedCallbacks {
                on_toggle_open: cb.on_toggle_advanced,
                on_env_tag: cb.on_env_tag,
                on_toggle_read_only: cb.on_toggle_read_only,
                on_jump_bookmark: cb.on_jump_bookmark,
                on_toggle_encrypt: cb.on_toggle_encrypt_generic,
            },
        ),
    );

    let (title, subtitle) = if draft.id.is_some() {
        (
            "Edit bookmark",
            format!("{} connection settings", draft.protocol.display_name()),
        )
    } else {
        (
            "New bookmark",
            "Save server details; secrets stay in the OS keychain".to_string(),
        )
    };

    let test_row = render_test_button(p, &draft.test_state, reduce_motion, cb.on_test);

    let header = ModalHeader {
        title,
        subtitle: Some(SharedString::from(subtitle)),
        glyph: Some(protocol_icon(draft.protocol)),
        icon_color: Some(p.text_primary),
        width: 520.0,
        reduce_motion,
        anim_id: "bookmark",
    };
    let on_cancel = std::rc::Rc::new(cb.on_cancel);
    let on_cancel_header = on_cancel.clone();
    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(test_row)
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .gap(px(8.0))
                .child(dialog_btn(
                    p,
                    "bm-cancel",
                    "Cancel",
                    false,
                    false,
                    Box::new(move |w, cx| on_cancel(w, cx)),
                ))
                .child(dialog_btn(p, "bm-save", "Save", true, false, cb.on_save)),
        );
    let close_cb: UiCallback = Box::new(move |w, cx| on_cancel_header(w, cx));
    if draft.protocol == ProtocolKind::Telegram {
        modal_shell_svg(p, header, TELEGRAM_ICON_PATH, Some(close_cb), form, footer)
            .into_any_element()
    } else {
        modal_shell(p, header, Some(close_cb), form, footer).into_any_element()
    }
}

fn render_test_button(
    p: Palette,
    state: &TestConnState,
    reduce_motion: bool,
    on_test: UiCallback,
) -> impl IntoElement {
    let testing = matches!(state, TestConnState::Testing);
    let mut btn = div()
        .id("bm-test")
        .h(px(32.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(if testing { p.primary } else { p.border_subtle })
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if testing { p.primary } else { p.text_primary });
    if testing {
        btn = btn
            .child(animate_spin_icon(
                IconName::LoaderCircle,
                13.0,
                p.primary,
                "bm-test-spin",
                reduce_motion,
            ))
            .child("Testing…");
    } else {
        btn = btn
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_test(w, cx))
            .child("Test connection");
    }

    let badge = match state {
        TestConnState::Idle | TestConnState::Testing => None,
        TestConnState::Ok(count) => Some(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.status_success)
                .child(icon(IconName::CircleCheck, 13.0, p.status_success))
                .child(format!("OK · {count} items"))
                .into_any_element(),
        ),
        TestConnState::Failed(msg) => {
            let detail = msg.clone();
            Some(
                div()
                    .id("bm-test-err")
                    .max_w(px(150.0))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.status_error)
                    .truncate()
                    .tooltip(move |w, cx| m3_tooltip_owned(p, detail.clone()).build(w, cx))
                    .child("Failed")
                    .into_any_element(),
            )
        }
    };
    let mut row = div().flex().items_center().gap(px(8.0)).child(btn);
    if let Some(b) = badge {
        row = row.child(b);
    }
    row
}

fn host_port_row(
    p: Palette,
    host: &Entity<InputState>,
    port: &Entity<InputState>,
) -> impl IntoElement {
    div()
        .flex()
        .gap(px(10.0))
        .child(div().flex_1().child(field_row(p, "Host", host)))
        .child(div().w(px(104.0)).child(field_row(p, "Port", port)))
}
