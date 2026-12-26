//! Material You encryption unlock key card for sharing `GBE1` Telegram Drive keys.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::update_modal_hero::warning_tint;
use crate::components::UiCallback;
use crate::icons::icon;
use crate::state::telegram::TelegramAccessDraft;
use crate::theme::Palette;

/// Render the `GBE1` encryption unlock key card (only shown when `draft.encrypt_files == true`).
pub(super) fn render_encryption_key_card(
    p: Palette,
    draft: &TelegramAccessDraft,
    on_toggle_reveal: UiCallback,
    on_copy_key: UiCallback,
    on_copy_bundle: UiCallback,
) -> impl IntoElement {
    let revealed = draft.revealed_key.as_ref().map(|s| s.expose_secret());
    let is_revealed = revealed.is_some();

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(26.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.0))
                        .bg(p.secondary_container)
                        .child(icon(IconName::KeyRound, 13.0, p.on_secondary_container)),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child("Encryption unlock key"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .children(is_revealed.then(|| {
                    div()
                        .text_size(px(10.5))
                        .text_color(p.status_warning)
                        .child("Auto-hides in 15s")
                }))
                .child(
                    div()
                        .h(px(20.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded(px(999.0))
                        .bg(p.secondary_container)
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_secondary_container)
                        .child("GBE1 · AES-256"),
                ),
        );

    let key_display = if draft.key_missing {
        div()
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(10.0))
            .bg(warning_tint(p))
            .text_size(px(11.5))
            .text_color(p.status_warning)
            .child(icon(IconName::ShieldAlert, 13.0, p.status_warning))
            .child("Unlock key is not saved in this device's OS keychain.")
            .into_any_element()
    } else {
        let value_text = match revealed {
            Some(plain) => plain.to_string(),
            None => "••••••••••••••••••••".to_string(),
        };
        let mut reveal_btn = div()
            .id("tg-key-reveal")
            .h(px(26.0))
            .px(px(9.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(5.0))
            .rounded(px(999.0))
            .bg(p.bg_surface)
            .border_1()
            .border_color(p.border_subtle)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_secondary)
            .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_toggle_reveal(w, cx))
            .child(icon(
                if is_revealed {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                },
                12.0,
                p.text_secondary,
            ))
            .child(if is_revealed { "Hide" } else { "Reveal" });
        if draft.busy {
            reveal_btn = reveal_btn.opacity(0.6);
        }

        div()
            .pl(px(12.0))
            .pr(px(6.0))
            .py(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .rounded(px(10.0))
            .bg(p.bg_input)
            .border_1()
            .border_color(if is_revealed {
                p.border_pill_active
            } else {
                p.border_subtle
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .text_color(if is_revealed {
                        p.text_primary
                    } else {
                        p.text_muted
                    })
                    .truncate()
                    .child(value_text),
            )
            .child(reveal_btn)
            .into_any_element()
    };

    let actions = (!draft.key_missing).then(|| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child("Share via Secret Chat or password manager — never in this drive."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("tg-key-copy-raw")
                            .h(px(28.0))
                            .px(px(11.0))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .rounded(px(999.0))
                            .bg(p.bg_surface)
                            .border_1()
                            .border_color(p.border_subtle)
                            .hover(move |s| s.bg(p.bg_hover))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| on_copy_key(w, cx))
                            .child(icon(IconName::Copy, 11.5, p.text_secondary))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text_primary)
                                    .child("Copy key"),
                            ),
                    )
                    .child(
                        div()
                            .id("tg-key-copy-bundle")
                            .h(px(28.0))
                            .px(px(11.0))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .rounded(px(999.0))
                            .bg(p.primary_container)
                            .border_1()
                            .border_color(p.border_pill_active)
                            .hover(move |s| s.opacity(0.9))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| on_copy_bundle(w, cx))
                            .child(icon(IconName::Link2, 11.5, p.on_primary_container))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.on_primary_container)
                                    .child("Copy bundle"),
                            ),
                    ),
            )
    });

    div()
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .rounded(px(16.0))
        .bg(p.bg_pane)
        .border_1()
        .border_color(p.border_subtle)
        .child(header)
        .child(key_display)
        .children(actions)
}
