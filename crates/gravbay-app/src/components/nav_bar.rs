//! Row 2 navigation controls and pill-shaped omnibox breadcrumb bar.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::{ProtocolKind, RemotePath};

use crate::components::chrome_ui::m3_tooltip;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, protocol_glyph};
use crate::motion::animate_spin_icon;
use crate::theme::Palette;

/// Props describing the current navigation state for Row 2.
pub struct NavBarProps<'a> {
    pub current_path: &'a RemotePath,
    pub host_label: Option<&'a str>,
    pub protocol: Option<ProtocolKind>,
    pub is_pool: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub can_up: bool,
    pub connected: bool,
    pub loading: bool,
    pub reduce_motion: bool,
    pub filter: &'a str,
}

/// Actions emitted by the navigation and omnibox bar.
pub struct NavBarCallbacks {
    pub on_back: UiCallback,
    pub on_forward: UiCallback,
    pub on_up: UiCallback,
    pub on_refresh: UiCallback,
    pub on_navigate: ArgCallback<RemotePath>,
    pub on_copy_path: UiCallback,
    pub on_filter: UiCallback,
    pub on_options: UiCallback,
}

/// Render the 44 px navigation row with Back/Forward/Up/Refresh and pill breadcrumb omnibox.
pub fn render_nav_bar(p: Palette, props: NavBarProps<'_>, cb: NavBarCallbacks) -> impl IntoElement {
    let lead_el = if props.is_pool {
        icon(IconName::Database, 14.0, p.text_secondary).into_any_element()
    } else {
        match props.protocol {
            Some(kind) => protocol_glyph(kind, 14.0, p.text_secondary).into_any_element(),
            None => icon(IconName::House, 14.0, p.text_secondary).into_any_element(),
        }
    };
    let crumbs = props.current_path.breadcrumbs();
    let total = crumbs.len();
    let on_nav = Rc::new(cb.on_navigate);

    let mut trail = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .overflow_hidden()
        .child(lead_el);

    if props.connected {
        let host = props.host_label.unwrap_or("Remote");
        trail = trail
            .child(icon(IconName::ChevronRight, 12.0, p.text_muted))
            .child(
                div()
                    .id("crumb-host")
                    .px(px(4.0))
                    .py(px(2.0))
                    .rounded(px(6.0))
                    .text_size(px(12.5))
                    .text_color(if total <= 1 {
                        p.text_primary
                    } else {
                        p.text_secondary
                    })
                    .font_weight(if total <= 1 {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .hover(move |s| s.bg(p.bg_hover))
                    .cursor_pointer()
                    .on_click({
                        let nav_cb = on_nav.clone();
                        move |_, w, cx| nav_cb(RemotePath::root(), w, cx)
                    })
                    .child(host.to_string()),
            );

        for (idx, (label, path)) in crumbs.into_iter().enumerate() {
            if idx == 0 {
                continue;
            }
            let is_last = idx + 1 == total;
            let nav_cb = on_nav.clone();
            trail = trail
                .child(icon(IconName::ChevronRight, 12.0, p.text_muted))
                .child(
                    div()
                        .id(SharedString::from(format!("crumb-{idx}")))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .text_size(px(12.5))
                        .font_weight(if is_last {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if is_last {
                            p.text_primary
                        } else {
                            p.text_secondary
                        })
                        .hover(move |s| s.bg(p.bg_hover))
                        .cursor_pointer()
                        .on_click(move |_, w, cx| nav_cb(path.clone(), w, cx))
                        .child(label),
                );
        }
        trail = trail.child(icon(IconName::ChevronRight, 12.0, p.text_muted));
    } else {
        trail = trail
            .child(icon(IconName::ChevronRight, 12.0, p.text_muted))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_secondary)
                    .child("Home"),
            );
    }

    let filter_active = !props.filter.is_empty();
    let omnibox = div()
        .flex_1()
        .min_w(px(0.0))
        .h(px(34.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(999.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border)
        .child(trail)
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(2.0))
                .when_filter_chip(p, filter_active, props.filter)
                .child(inline_btn(
                    p,
                    "omnibox-copy",
                    IconName::Copy,
                    "Copy current path",
                    props.connected,
                    false,
                    cb.on_copy_path,
                ))
                .child(inline_btn(
                    p,
                    "omnibox-search",
                    IconName::Search,
                    "Filter entries",
                    true,
                    filter_active,
                    cb.on_filter,
                )),
        );

    div()
        .h(px(44.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .bg(p.bg_window)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(nav_btn(
                    p,
                    "nav-back",
                    IconName::ArrowLeft,
                    "Back",
                    props.can_back,
                    cb.on_back,
                ))
                .child(nav_btn(
                    p,
                    "nav-fwd",
                    IconName::ArrowRight,
                    "Forward",
                    props.can_forward,
                    cb.on_forward,
                ))
                .child(nav_btn(
                    p,
                    "nav-up",
                    IconName::ArrowUp,
                    "Up one folder",
                    props.can_up,
                    cb.on_up,
                ))
                .child(refresh_btn(
                    p,
                    props.connected,
                    props.loading,
                    props.reduce_motion,
                    cb.on_refresh,
                )),
        )
        .child(omnibox)
        .child(nav_btn(
            p,
            "nav-options",
            IconName::SlidersHorizontal,
            "View options",
            true,
            cb.on_options,
        ))
}

trait FilterChipExt: ParentElement + Sized {
    fn when_filter_chip(self, p: Palette, active: bool, filter: &str) -> Self {
        if !active {
            return self;
        }
        self.child(
            div()
                .h(px(20.0))
                .px(px(8.0))
                .mr(px(4.0))
                .flex()
                .items_center()
                .rounded(px(999.0))
                .bg(p.bg_pill_active)
                .border_1()
                .border_color(p.border_pill_active)
                .text_size(px(11.0))
                .text_color(p.text_primary)
                .child(filter.to_string()),
        )
    }
}

impl FilterChipExt for gpui_kit::Div {}

fn refresh_btn(
    p: Palette,
    enabled: bool,
    loading: bool,
    reduce_motion: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let glyph = if loading {
        animate_spin_icon(
            IconName::RefreshCw,
            15.0,
            p.primary,
            "nav-refresh-spin",
            reduce_motion,
        )
    } else {
        icon(
            IconName::RefreshCw,
            15.0,
            if enabled {
                p.text_primary
            } else {
                p.text_muted
            },
        )
        .into_any_element()
    };
    let mut el = div()
        .id("nav-refresh")
        .w(px(30.0))
        .h(px(30.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .tooltip(move |w, cx| m3_tooltip(p, "Refresh", None).build(w, cx))
        .child(glyph);
    if enabled && !loading {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    }
    el
}

fn nav_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    tooltip: &'static str,
    enabled: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .w(px(30.0))
        .h(px(30.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .tooltip(move |w, cx| m3_tooltip(p, tooltip, None).build(w, cx))
        .child(icon(
            glyph,
            15.0,
            if enabled {
                p.text_primary
            } else {
                p.text_muted
            },
        ));
    if enabled {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    }
    el
}

fn inline_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    tooltip: &'static str,
    enabled: bool,
    active: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .w(px(26.0))
        .h(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .tooltip(move |w, cx| m3_tooltip(p, tooltip, None).build(w, cx))
        .child(icon(
            glyph,
            13.5,
            if active {
                p.primary
            } else if enabled {
                p.text_secondary
            } else {
                p.text_muted
            },
        ));
    if enabled {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    }
    el
}
