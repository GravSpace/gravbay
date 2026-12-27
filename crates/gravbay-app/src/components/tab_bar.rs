//! Unified 44 px title & pill tab bar matching the obsidian desktop explorer layout.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, rgba, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::components::chrome_ui::m3_tooltip;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, protocol_glyph};
use crate::motion::animate_tab_enter;
use crate::state::tabs::{SessionTab, TabConnState};
use crate::theme::Palette;

/// Callbacks wired into the unified top tab strip.
pub struct TabBarCallbacks {
    pub on_toggle_sidebar: UiCallback,
    pub on_switch: ArgCallback<u64>,
    pub on_close: ArgCallback<u64>,
    pub on_new: UiCallback,
    pub on_toggle_theme: UiCallback,
    pub on_open_palette: UiCallback,
}

/// Render the integrated top chrome bar (sidebar toggle, pill tabs, new tab, theme & palette).
pub fn render_tab_bar(
    p: Palette,
    tabs: &[SessionTab],
    active_id: u64,
    sidebar_open: bool,
    reduce_motion: bool,
    cb: TabBarCallbacks,
) -> impl IntoElement {
    let on_switch = Rc::new(cb.on_switch);
    let on_close = Rc::new(cb.on_close);
    let transparent = rgba(0x00000000);

    let mut left = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .pl(if cfg!(target_os = "macos") {
            px(74.0)
        } else {
            px(4.0)
        })
        .overflow_hidden()
        .child(
            div()
                .id("sidebar-toggle")
                .w(px(28.0))
                .h(px(28.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .tooltip(move |w, cx| {
                    m3_tooltip(
                        p,
                        if sidebar_open {
                            "Hide sidebar"
                        } else {
                            "Show sidebar"
                        },
                        None,
                    )
                    .build(w, cx)
                })
                .on_click(move |_, w, cx| (cb.on_toggle_sidebar)(w, cx))
                .child(icon(
                    if sidebar_open {
                        IconName::PanelLeftClose
                    } else {
                        IconName::PanelLeftOpen
                    },
                    15.0,
                    p.text_secondary,
                )),
        );

    for tab in tabs {
        let id = tab.id;
        let is_active = id == active_id;
        let conn_state = tab.conn_state();
        let dot_color = match conn_state {
            TabConnState::Connected => Some(p.status_success),
            TabConnState::Disconnected => Some(p.status_error),
            TabConnState::Idle => None,
        };
        let icon_color = dot_color.unwrap_or(if is_active {
            p.text_secondary
        } else {
            p.text_muted
        });
        let tab_icon_el = match tab.bookmark.as_ref() {
            Some(b) if b.id.starts_with("pool:") => {
                icon(IconName::Database, 14.0, icon_color).into_any_element()
            }
            Some(b) => protocol_glyph(b.protocol, 14.0, icon_color).into_any_element(),
            None => icon(IconName::Folder, 14.0, icon_color).into_any_element(),
        };
        let label = if tab.bookmark.is_some() {
            tab.label().to_string()
        } else {
            "Home".to_string()
        };
        let switch_cb = on_switch.clone();
        let close_cb = on_close.clone();

        let pill = div()
            .id(SharedString::from(format!("tab-{id}")))
            .h(px(30.0))
            .max_w(px(210.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(999.0))
            .bg(if is_active {
                p.secondary_container
            } else {
                transparent
            })
            .border_1()
            .border_color(if is_active {
                p.border_pill_active
            } else {
                transparent
            })
            .hover(move |s| if is_active { s } else { s.bg(p.bg_hover) })
            .cursor_pointer()
            .on_click(move |_, w, cx| switch_cb(id, w, cx))
            .child(tab_icon_el)
            .child(match dot_color {
                Some(color) => div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .flex_shrink_0()
                    .rounded(px(3.0))
                    .bg(color)
                    .into_any_element(),
                None => div().into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5))
                    .font_weight(if is_active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_active {
                        p.on_secondary_container
                    } else {
                        p.text_secondary
                    })
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .id(SharedString::from(format!("tab-close-{id}")))
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(999.0))
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        close_cb(id, w, cx);
                    })
                    .child(icon(IconName::Close, 11.0, p.text_muted)),
            );
        left = left.child(animate_tab_enter(div().child(pill), id, reduce_motion));
    }

    left = left.child(
        div()
            .id("tab-new")
            .w(px(28.0))
            .h(px(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(999.0))
            .bg(p.bg_pill_idle)
            .border_1()
            .border_color(p.border_subtle)
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .tooltip(move |w, cx| {
                m3_tooltip(
                    p,
                    "New tab",
                    Some(if cfg!(target_os = "macos") {
                        "⌘T"
                    } else {
                        "Ctrl+T"
                    }),
                )
                .build(w, cx)
            })
            .on_click(move |_, w, cx| (cb.on_new)(w, cx))
            .child(icon(IconName::Plus, 14.0, p.text_secondary)),
    );

    let shortcut = if cfg!(target_os = "macos") {
        "⌘⇧P"
    } else {
        "Ctrl+Shift+P"
    };

    let right = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id("theme-toggle")
                .w(px(28.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .tooltip(move |w, cx| {
                    m3_tooltip(
                        p,
                        if p.is_dark {
                            "Switch to light theme"
                        } else {
                            "Switch to dark theme"
                        },
                        None,
                    )
                    .build(w, cx)
                })
                .on_click(move |_, w, cx| (cb.on_toggle_theme)(w, cx))
                .child(icon(
                    if p.is_dark {
                        IconName::Sun
                    } else {
                        IconName::Moon
                    },
                    14.0,
                    p.text_secondary,
                )),
        )
        .child(
            div()
                .id("palette-trigger")
                .h(px(26.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .rounded(px(999.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                .cursor_pointer()
                .tooltip(move |w, cx| m3_tooltip(p, "Command palette", Some(shortcut)).build(w, cx))
                .on_click(move |_, w, cx| (cb.on_open_palette)(w, cx))
                .child(shortcut),
        );

    div()
        .h(px(44.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .bg(p.bg_window)
        .child(left)
        .child(right)
}
