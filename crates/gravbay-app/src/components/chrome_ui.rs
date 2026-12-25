//! Material You tooltip and context-menu item builders shared across chrome components.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{div, px, App, ClickEvent, FontWeight, IntoElement, ParentElement, Styled, Window};

use crate::icons::icon;
use crate::theme::Palette;

/// Apply consistent Material You width constraints to a `PopupMenu`.
pub fn styled_menu(menu: PopupMenu) -> PopupMenu {
    menu.min_w(px(228.0)).max_w(px(300.0))
}

/// Build a sleek Material You tooltip bubble with optional right-aligned shortcut hint.
pub fn m3_tooltip(p: Palette, label: &'static str, shortcut: Option<&'static str>) -> Tooltip {
    m3_tooltip_owned_inner(p, label.to_string(), shortcut)
}

/// Build a sleek Material You tooltip bubble from an owned string.
pub fn m3_tooltip_owned(p: Palette, label: String) -> Tooltip {
    m3_tooltip_owned_inner(p, label, None)
}

fn m3_tooltip_owned_inner(p: Palette, label: String, shortcut: Option<&'static str>) -> Tooltip {
    Tooltip::element(move |_, _| {
        let mut row = div().flex().items_center().gap(px(8.0)).child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_primary)
                .child(label.clone()),
        );
        if let Some(key) = shortcut {
            row = row.child(
                div()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(5.0))
                    .bg(p.bg_hover)
                    .border_1()
                    .border_color(p.border_subtle)
                    .text_size(px(10.0))
                    .text_color(p.text_secondary)
                    .child(key),
            );
        }
        row
    })
    .bg(p.bg_input)
    .text_color(p.text_primary)
    .border_1()
    .border_color(p.border)
    .rounded(px(10.0))
    .px(px(10.0))
    .py(px(5.0))
}

/// Build a compact, crisp Material You menu row with 14 px Lucide icon and shortcut hint.
pub fn m3_menu_item(
    p: Palette,
    glyph: IconName,
    label: &'static str,
    shortcut: Option<&'static str>,
    danger: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    let fg = if disabled {
        p.text_muted
    } else if danger {
        p.status_error
    } else {
        p.text_primary
    };
    let icon_fg = if disabled {
        p.text_muted
    } else if danger {
        p.status_error
    } else {
        p.text_secondary
    };

    PopupMenuItem::element(move |_, _| {
        let mut row = div()
            .flex_1()
            .min_w(px(0.0))
            .h(px(28.0))
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(icon(glyph, 14.0, icon_fg))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .truncate()
                            .child(label),
                    ),
            );
        if let Some(key) = shortcut {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(if danger { p.status_error } else { p.text_muted })
                    .child(key),
            );
        }
        row
    })
    .accessibility_label(label)
    .disabled(disabled)
    .on_click(on_click)
}

/// Compact tonal pill badge indicating an active/connected remote session.
pub fn connected_badge(p: Palette, label: &'static str) -> impl IntoElement {
    let tint = if p.is_dark {
        gpui_kit::rgba(0x7DDCA524)
    } else {
        gpui_kit::rgba(0x16794B1A)
    };
    let border = if p.is_dark {
        gpui_kit::rgba(0x7DDCA544)
    } else {
        gpui_kit::rgba(0x16794B38)
    };
    status_pill(label, p.status_success, tint, border)
}

/// Compact tonal pill badge indicating a dropped/disconnected remote session.
pub fn disconnected_badge(p: Palette, label: &'static str) -> impl IntoElement {
    let tint = if p.is_dark {
        gpui_kit::rgba(0xFFB4AB22)
    } else {
        gpui_kit::rgba(0xBA1A1A16)
    };
    let border = if p.is_dark {
        gpui_kit::rgba(0xFFB4AB44)
    } else {
        gpui_kit::rgba(0xBA1A1A36)
    };
    status_pill(label, p.status_error, tint, border)
}

fn status_pill(
    label: &'static str,
    fg: gpui_kit::Rgba,
    tint: gpui_kit::Rgba,
    border: gpui_kit::Rgba,
) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .h(px(18.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(999.0))
        .bg(tint)
        .border_1()
        .border_color(border)
        .child(div().w(px(5.0)).h(px(5.0)).rounded(px(3.0)).bg(fg))
        .child(
            div()
                .text_size(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(label),
        )
}
