//! Storage Pool group encryption card rendered inside `Settings → Security`.
//!
//! One shared `GBE1` passphrase governs the entire Storage Pools group (`pool_group:enc`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{div, px, Entity, FontWeight, IntoElement, ParentElement, Styled};
use gravbay_core::{PoolEncryptionMode, PoolEncryptionSettings};

use crate::components::settings_modal::{pill, setting_row};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::theme::Palette;

/// Callbacks for the Storage Pool Group Encryption controls.
pub struct PoolEncryptionCallbacks {
    pub on_mode: ArgCallback<PoolEncryptionMode>,
    pub on_toggle_skip_member_enc: UiCallback,
    pub on_save_passphrase: UiCallback,
    pub on_toggle_reveal: UiCallback,
    pub on_copy_bundle: UiCallback,
    pub on_import_bundle: UiCallback,
}

/// View state passed into the group encryption card.
pub struct PoolEncryptionCardProps<'a> {
    pub settings: &'a PoolEncryptionSettings,
    pub has_saved_key: bool,
    pub revealed_key: Option<&'a str>,
    pub key_input: Option<&'a Entity<InputState>>,
}

/// Render the shared Storage Pool group encryption section (Material You tonal surface).
pub fn render_pool_encryption_card(
    p: Palette,
    props: PoolEncryptionCardProps<'_>,
    cb: PoolEncryptionCallbacks,
) -> impl IntoElement {
    let cb = Rc::new(cb);
    let cb_off = cb.clone();
    let cb_content = cb.clone();
    let cb_names = cb.clone();
    let cb_skip = cb.clone();
    let cb_save = cb.clone();
    let cb_rev = cb.clone();
    let cb_cpy = cb.clone();
    let cb_imp = cb.clone();

    let mode = props.settings.mode;
    let status_chip = if !mode.is_enabled() {
        ("Disabled", p.text_muted, p.bg_selected)
    } else if props.has_saved_key {
        ("Key ready", p.status_success, p.bg_window)
    } else {
        ("Key missing", p.status_warning, p.bg_window)
    };

    let mut card = div()
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon(IconName::Lock, 13.0, p.text_primary))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_primary)
                                .child("Storage Pool group encryption (GBE1)"),
                        ),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(999.0))
                        .bg(status_chip.2)
                        .border_1()
                        .border_color(p.border_subtle)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(status_chip.1)
                        .child(status_chip.0),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child("One shared passphrase in OS keychain secures all Storage Pools together."),
        )
        .child(
            setting_row(p, "Encryption mode", "Applies to newly uploaded pool files").child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(pill(
                        p,
                        "pool-enc-off",
                        "Off",
                        mode == PoolEncryptionMode::Off,
                        move |w, cx| (cb_off.on_mode)(PoolEncryptionMode::Off, w, cx),
                    ))
                    .child(pill(
                        p,
                        "pool-enc-content",
                        "Content",
                        mode == PoolEncryptionMode::ContentOnly,
                        move |w, cx| (cb_content.on_mode)(PoolEncryptionMode::ContentOnly, w, cx),
                    ))
                    .child(pill(
                        p,
                        "pool-enc-names",
                        "Content+Names",
                        mode == PoolEncryptionMode::ContentAndNames,
                        move |w, cx| (cb_names.on_mode)(PoolEncryptionMode::ContentAndNames, w, cx),
                    )),
            ),
        );

    if mode.is_enabled() {
        let mut key_row = div().flex().items_center().gap(px(6.0));
        if let Some(inp) = props.key_input {
            key_row = key_row.child(div().flex_1().child(Input::new(inp).cleanable(false).mask_toggle()));
        }
        key_row = key_row.child(pill(
            p,
            "pool-enc-save-key",
            if props.has_saved_key { "Update key" } else { "Save key" },
            false,
            move |w, cx| (cb_save.on_save_passphrase)(w, cx),
        ));

        let mask = props.revealed_key.unwrap_or("••••••••••••");
        card = card
            .child(key_row)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .bg(p.bg_window)
                            .border_1()
                            .border_color(p.border_subtle)
                            .text_size(px(11.0))
                            .text_color(if props.revealed_key.is_some() {
                                p.text_primary
                            } else {
                                p.text_muted
                            })
                            .truncate()
                            .child(mask.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .child(pill(
                                p,
                                "pool-enc-reveal",
                                if props.revealed_key.is_some() { "Hide" } else { "Reveal" },
                                props.revealed_key.is_some(),
                                move |w, cx| (cb_rev.on_toggle_reveal)(w, cx),
                            ))
                            .child(pill(
                                p,
                                "pool-enc-copy-bundle",
                                "Copy bundle",
                                false,
                                move |w, cx| (cb_cpy.on_copy_bundle)(w, cx),
                            ))
                            .child(pill(
                                p,
                                "pool-enc-import-bundle",
                                "Paste bundle",
                                false,
                                move |w, cx| (cb_imp.on_import_bundle)(w, cx),
                            )),
                    ),
            )
            .child(
                setting_row(
                    p,
                    "Avoid double-encryption",
                    "Skip pool layer for already-encrypted Telegram drives",
                )
                .child(pill(
                    p,
                    "pool-enc-skip-tg",
                    if props.settings.skip_if_member_encrypted {
                        "On"
                    } else {
                        "Off"
                    },
                    props.settings.skip_if_member_encrypted,
                    move |w, cx| (cb_skip.on_toggle_skip_member_enc)(w, cx),
                )),
            );
    }

    card
}
