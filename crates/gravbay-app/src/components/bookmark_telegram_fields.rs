//! Telegram Drive form section extracted from `bookmark_modal.rs`.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::{TelegramFormat, TelegramTarget};

use crate::components::modal_ui::{
    checkbox_card, field_row, label_text, password_field_row, segmented_item, segmented_track,
};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::theme::Palette;

/// Render compact Telegram MTProto bookmark fields (quiet monochrome chrome).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_telegram_fields(
    p: Palette,
    api_id: &Entity<InputState>,
    api_hash: &Entity<InputState>,
    tg_target: TelegramTarget,
    tg_format: TelegramFormat,
    chat_id: &Entity<InputState>,
    db_path: &Entity<InputState>,
    encrypt_files: bool,
    use_topics: bool,
    enc_passphrase: &Entity<InputState>,
    on_tg_target: ArgCallback<TelegramTarget>,
    on_tg_format: ArgCallback<TelegramFormat>,
    on_toggle_encrypt: UiCallback,
    on_toggle_topics: UiCallback,
    on_import_bundle: UiCallback,
) -> impl IntoElement {
    let fmt_cb = std::rc::Rc::new(on_tg_format);
    let cb_gb = fmt_cb.clone();
    let cb_gs = fmt_cb;
    let is_gravspace = tg_format == TelegramFormat::Gravspace;
    let format_row = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(label_text(p, "Drive format"))
        .child(segmented_track(
            p,
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(segmented_item(
                    p,
                    "tg-fmt-gravbay",
                    "Gravbay",
                    !is_gravspace,
                    move |w, cx| cb_gb(TelegramFormat::Gravbay, w, cx),
                ))
                .child(segmented_item(
                    p,
                    "tg-fmt-gravspace",
                    "Gravspace (storage-object)",
                    is_gravspace,
                    move |w, cx| cb_gs(TelegramFormat::Gravspace, w, cx),
                )),
        ));
    let target_cb = std::rc::Rc::new(on_tg_target);
    let cb_ch = target_cb.clone();
    let cb_sg = target_cb.clone();
    let cb_sm = target_cb;
    let import_btn = div()
        .id("bm-tg-import-bundle")
        .h(px(24.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(999.0))
        .bg(p.primary_container)
        .border_1()
        .border_color(p.border_pill_active)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.on_primary_container)
        .hover(move |s| s.opacity(0.9))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_import_bundle(w, cx))
        .child(icon(IconName::KeyRound, 11.0, p.on_primary_container))
        .child("Paste unlock bundle");
    let target_row = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(label_text(p, "Storage target"))
                .child(import_btn),
        )
        .child(segmented_track(
            p,
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(segmented_item(
                    p,
                    "tg-target-channel",
                    "Channel",
                    tg_target == TelegramTarget::Channel,
                    move |w, cx| cb_ch(TelegramTarget::Channel, w, cx),
                ))
                .child(segmented_item(
                    p,
                    "tg-target-group",
                    "Supergroup",
                    tg_target == TelegramTarget::Supergroup,
                    move |w, cx| cb_sg(TelegramTarget::Supergroup, w, cx),
                ))
                .child(segmented_item(
                    p,
                    "tg-target-saved",
                    "Saved",
                    tg_target == TelegramTarget::SavedMessages,
                    move |w, cx| cb_sm(TelegramTarget::SavedMessages, w, cx),
                )),
        ));

    let id_row = if tg_target == TelegramTarget::SavedMessages {
        div().child(field_row(p, "API ID", api_id))
    } else {
        let label = if tg_target == TelegramTarget::Supergroup {
            "Supergroup ID (blank = Gravbay Drive)"
        } else {
            "Channel ID (blank = Gravbay Drive)"
        };
        div()
            .flex()
            .gap(px(10.0))
            .child(div().w(px(150.0)).child(field_row(p, "API ID", api_id)))
            .child(div().flex_1().child(field_row(p, label, chat_id)))
    };

    let mut section = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(format_row)
        .child(target_row)
        .child(id_row)
        .child(password_field_row(p, "API Hash (OS keychain)", api_hash));

    if is_gravspace {
        return section
            .child(field_row(
                p,
                "storage-object DB path (optional · telegram.db, read-only)",
                db_path,
            ))
            .child(password_field_row(
                p,
                "Gravspace unlock passphrase (optional · OS keychain)",
                enc_passphrase,
            ))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child("Read-only index compatible with storage-object; new uploads are sent as raw unmanaged files. Provide telegram.db + passphrase (or paste a gravspace-key:v1 bundle) to decrypt GVTG files."),
            );
    }

    section = section.child(checkbox_card(
        p,
        "bm-tg-encrypt",
        "Encrypt uploaded files (AES-256-GCM)",
        encrypt_files,
        on_toggle_encrypt,
    ));

    if tg_target == TelegramTarget::Supergroup {
        section = section
            .child(checkbox_card(
                p,
                "bm-tg-topics",
                "Map top-level folders to Forum Topics",
                use_topics,
                on_toggle_topics,
            ))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child("Requires Topics enabled in the Telegram Supergroup settings. Nested subfolders stay virtual."),
            );
    }

    if encrypt_files {
        section = section
            .child(password_field_row(
                p,
                "Encryption passphrase (OS keychain)",
                enc_passphrase,
            ))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child("Payloads are encrypted before upload; existing plaintext files remain readable. Keep this passphrase to access encrypted files on other devices."),
            );
    }

    section.child(
        div()
            .text_size(px(11.0))
            .text_color(p.text_muted)
            .child("Get API ID and API Hash at my.telegram.org. Sign-in uses phone, OTP, and optional 2FA."),
    )
}
