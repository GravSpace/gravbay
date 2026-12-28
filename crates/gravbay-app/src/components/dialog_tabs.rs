//! Shared Material You segmented tab bar for multi-tab dialogs (Settings, Storage Pool).

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, rgba, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::UiCallback;
use crate::icons::icon;
use crate::theme::Palette;

/// Single tab definition rendered inside [`dialog_tab_bar`].
pub struct DialogTabItem {
    pub id: &'static str,
    pub label: &'static str,
    pub glyph: IconName,
    pub active: bool,
    pub on_click: UiCallback,
}

/// Render a cohesive Material You tonal tab bar with crisp icons and hover feedback.
pub fn dialog_tab_bar(p: Palette, tabs: Vec<DialogTabItem>) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    let mut bar = div()
        .w_full()
        .p(px(3.0))
        .flex()
        .items_center()
        .gap(px(3.0))
        .rounded(px(12.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle);

    for tab in tabs {
        let active = tab.active;
        let on_click = tab.on_click;
        let fg = if active {
            p.on_secondary_container
        } else {
            p.text_secondary
        };
        bar = bar.child(
            div()
                .id(tab.id)
                .flex_1()
                .min_w(px(0.0))
                .h(px(32.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(if active {
                    p.border_pill_active
                } else {
                    transparent
                })
                .bg(if active {
                    p.secondary_container
                } else {
                    transparent
                })
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(fg)
                .hover(move |s| {
                    if active {
                        s
                    } else {
                        s.bg(p.bg_hover).text_color(p.text_primary)
                    }
                })
                .cursor_pointer()
                .on_click(move |_, w, cx| on_click(w, cx))
                .child(icon(tab.glyph, 13.5, fg))
                .child(div().truncate().child(tab.label)),
        );
    }
    bar
}
