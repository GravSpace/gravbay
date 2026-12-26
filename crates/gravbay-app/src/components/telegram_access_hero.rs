//! Tonal Material You hero summary and index status cards for Telegram Manage Access.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::RemoteAccessSnapshot;

use crate::components::update_modal_hero::success_tint;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::theme::Palette;

/// Render the M3 `primary_container` hero card summarizing role, target, encryption, and index.
pub(super) fn render_access_hero(
    p: Palette,
    snap: &RemoteAccessSnapshot,
    encrypt_files: bool,
    on_copy_id: ArgCallback<String>,
) -> impl IntoElement {
    let role_badge = div()
        .h(px(24.0))
        .px(px(10.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(p.primary)
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.on_primary)
        .child(snap.summary.role_label.clone());

    let enc_chip = if encrypt_files {
        div()
            .h(px(24.0))
            .px(px(9.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(999.0))
            .bg(success_tint(p))
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.status_success)
            .child(icon(IconName::Shield, 11.5, p.status_success))
            .child("Encrypted")
            .into_any_element()
    } else {
        div()
            .h(px(24.0))
            .px(px(9.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(999.0))
            .bg(p.bg_surface)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_secondary)
            .child("Standard")
            .into_any_element()
    };

    let mut top = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w(px(0.0))
                .child(role_badge)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_primary_container)
                        .truncate()
                        .child(snap.summary.target_kind.clone()),
                )
                .child(enc_chip),
        );

    if let Some(id_str) = snap.summary.target_id.clone() {
        let copy_id = id_str.clone();
        top = top.child(
            div()
                .id("tg-acc-copy-id")
                .h(px(26.0))
                .px(px(10.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded(px(999.0))
                .bg(p.bg_surface)
                .border_1()
                .border_color(p.border_pill_active)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_copy_id(copy_id.clone(), w, cx))
                .child(icon(IconName::Copy, 11.5, p.on_primary_container))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_primary_container)
                        .child(format!("ID {id_str}")),
                ),
        );
    }

    let mut card = div()
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .rounded(px(16.0))
        .bg(p.primary_container)
        .border_1()
        .border_color(p.border_pill_active)
        .child(top);
    if let Some(note) = &snap.summary.manifest_note {
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon(IconName::Database, 12.0, p.on_primary_container))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.5))
                        .text_color(p.on_primary_container)
                        .opacity(0.85)
                        .truncate()
                        .child(note.clone()),
                ),
        );
    }
    card
}

/// Render the tonal Index & Sync status bar with Compact / Rebuild pill actions.
pub(super) fn render_index_card(
    p: Palette,
    oplog_pending: Option<usize>,
    can_compact: bool,
    busy: bool,
    on_compact: UiCallback,
    on_rebuild: UiCallback,
) -> impl IntoElement {
    let pending = oplog_pending.unwrap_or(0);
    let has_pending = pending > 0;
    let status_text = if has_pending {
        format!("{pending} pending oplog update(s)")
    } else {
        "Snapshot up to date".to_string()
    };
    let dot_color = if has_pending {
        p.status_warning
    } else {
        p.status_success
    };
    let card_bg = if has_pending {
        p.secondary_container
    } else {
        p.bg_pane
    };
    let text_col = if has_pending {
        p.on_secondary_container
    } else {
        p.text_secondary
    };

    let mut actions = div().flex().items_center().gap(px(6.0)).flex_shrink_0();
    if can_compact {
        actions = actions.child(pill_action_btn(
            p,
            "tg-acc-compact-index",
            "Compact",
            true,
            busy,
            on_compact,
        ));
    }
    actions = actions.child(pill_action_btn(
        p,
        "tg-acc-rebuild-index",
        "Rebuild",
        false,
        busy,
        on_rebuild,
    ));

    div()
        .px(px(14.0))
        .py(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .rounded(px(14.0))
        .bg(card_bg)
        .border_1()
        .border_color(if has_pending {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .w(px(8.0))
                        .h(px(8.0))
                        .flex_shrink_0()
                        .rounded(px(999.0))
                        .bg(dot_color),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_col)
                        .truncate()
                        .child(status_text),
                ),
        )
        .child(actions)
}

fn pill_action_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    emphasized: bool,
    disabled: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .h(px(28.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(if emphasized {
            p.bg_surface
        } else {
            p.bg_pill_idle
        })
        .border_1()
        .border_color(if emphasized {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if disabled {
            p.text_muted
        } else if emphasized {
            p.text_primary
        } else {
            p.text_secondary
        })
        .child(label);
    if !disabled {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    } else {
        el = el.opacity(0.55);
    }
    el
}
