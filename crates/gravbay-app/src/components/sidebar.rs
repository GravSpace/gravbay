//! Collapsible 232 px left sidebar with Home, auto-grouped Pinned servers, and context menus.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    div, img, px, rgba, App, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Window,
};
use gravbay_core::Bookmark;

use crate::components::chrome_ui::{connected_badge, disconnected_badge, m3_tooltip};
use crate::components::sidebar_helpers::{
    bookmark_subtitle, build_bookmark_menu, should_group_bookmarks,
};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, protocol_glyph, BRAND_LOGO_PATH};
use crate::state::tabs::BookmarkConnState;
use crate::theme::Palette;

/// Actions emitted by sidebar interactions and bookmark context menus.
pub struct SidebarCallbacks {
    pub on_home: UiCallback,
    pub on_select: ArgCallback<String>,
    pub on_connect: ArgCallback<String>,
    pub on_reconnect: ArgCallback<String>,
    pub on_disconnect: ArgCallback<String>,
    pub on_manage_access: ArgCallback<String>,
    pub on_connect_new_tab: ArgCallback<String>,
    pub on_new: UiCallback,
    pub on_import_ssh: UiCallback,
    pub on_edit_id: ArgCallback<String>,
    pub on_duplicate_id: ArgCallback<String>,
    pub on_delete_id: ArgCallback<String>,
    pub on_settings: UiCallback,
}

/// Render the refined 232 px sidebar with subtle luminous pills and context menus.
pub fn render_sidebar(
    p: Palette,
    bookmarks: &[Bookmark],
    selected_id: Option<&str>,
    home_active: bool,
    conn_states: &HashMap<String, BookmarkConnState>,
    cb: SidebarCallbacks,
) -> impl IntoElement {
    let shared = Rc::new(cb);

    let mut list = div().flex().flex_col().gap(px(3.0));
    if bookmarks.is_empty() {
        list = list.child(
            div()
                .mx(px(4.0))
                .px(px(12.0))
                .py(px(14.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .rounded(px(10.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_secondary)
                        .child("No pinned servers"),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child("Click + or import ~/.ssh/config."),
                ),
        );
    } else if should_group_bookmarks(bookmarks) {
        let mut order: Vec<String> = Vec::new();
        for bm in bookmarks {
            let label = bm
                .group
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .unwrap_or("Other")
                .to_string();
            if !order.contains(&label) {
                order.push(label);
            }
        }
        for group_name in order {
            list = list.child(
                div()
                    .mt(px(8.0))
                    .mb(px(2.0))
                    .px(px(10.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_muted)
                    .child(group_name.clone()),
            );
            for bm in bookmarks.iter().filter(|b| {
                b.group
                    .as_deref()
                    .map(str::trim)
                    .filter(|g| !g.is_empty())
                    .unwrap_or("Other")
                    == group_name
            }) {
                let conn_state = conn_states
                    .get(&bm.id)
                    .copied()
                    .unwrap_or(BookmarkConnState::Idle);
                let is_selected = selected_id == Some(bm.id.as_str());
                list = list.child(render_bookmark_row(
                    p,
                    bm,
                    is_selected,
                    conn_state,
                    shared.clone(),
                ));
            }
        }
    } else {
        for bm in bookmarks {
            let conn_state = conn_states
                .get(&bm.id)
                .copied()
                .unwrap_or(BookmarkConnState::Idle);
            let is_selected = selected_id == Some(bm.id.as_str());
            list = list.child(render_bookmark_row(
                p,
                bm,
                is_selected,
                conn_state,
                shared.clone(),
            ));
        }
    }

    let on_home_cb = shared.clone();
    let on_import_cb = shared.clone();
    let on_new_cb = shared.clone();
    let on_settings_cb = shared.clone();

    let header = div()
        .mt(px(14.0))
        .mb(px(4.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child("Pinned"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(tiny_icon_btn(
                    p,
                    "bm-import",
                    IconName::KeyRound,
                    "Import SSH config",
                    move |w, cx| {
                        (on_import_cb.on_import_ssh)(w, cx);
                    },
                ))
                .child(tiny_icon_btn(
                    p,
                    "bm-new",
                    IconName::Plus,
                    "New bookmark",
                    move |w, cx| {
                        (on_new_cb.on_new)(w, cx);
                    },
                )),
        );

    let brand = div()
        .h(px(32.0))
        .mb(px(4.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            img(BRAND_LOGO_PATH)
                .w(px(20.0))
                .h(px(20.0))
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child("Gravbay"),
        );

    let top = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(brand)
        .child(nav_item(
            p,
            "sb-home",
            IconName::House,
            "Home",
            home_active,
            move |w, cx| (on_home_cb.on_home)(w, cx),
        ))
        .child(header)
        .child(list);

    let footer = div()
        .flex_shrink_0()
        .pt(px(8.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(div().h(px(1.0)).w_full().bg(p.border_subtle))
        .child(nav_item(
            p,
            "sb-settings",
            IconName::Settings,
            "Settings",
            false,
            move |w, cx| (on_settings_cb.on_settings)(w, cx),
        ));

    div()
        .w(px(232.0))
        .flex_shrink_0()
        .h_full()
        .px(px(10.0))
        .pt(px(6.0))
        .pb(px(10.0))
        .flex()
        .flex_col()
        .justify_between()
        .bg(p.bg_window)
        .child(
            div()
                .id("sidebar-scroll")
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .child(top),
        )
        .child(footer)
}

fn nav_item(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    div()
        .id(id)
        .h(px(36.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(999.0))
        .bg(if active {
            p.secondary_container
        } else {
            transparent
        })
        .hover(move |s| if active { s } else { s.bg(p.bg_hover) })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(icon(
            glyph,
            15.0,
            if active {
                p.on_secondary_container
            } else {
                p.text_secondary
            },
        ))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    p.on_secondary_container
                } else {
                    p.text_secondary
                })
                .child(label),
        )
}

fn render_bookmark_row(
    p: Palette,
    bm: &Bookmark,
    selected: bool,
    conn_state: BookmarkConnState,
    cb: Rc<SidebarCallbacks>,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    let active = conn_state.is_active_connected();
    let connected = conn_state.is_connected();
    let disconnected = conn_state.is_disconnected();
    let highlighted = active || selected;
    let subtitle = bookmark_subtitle(bm);
    let id_click = bm.id.clone();
    let id_menu = bm.id.clone();
    let id_edit_btn = bm.id.clone();
    let cb_click = cb.clone();
    let cb_menu = cb.clone();
    let show_access = connected
        && matches!(
            bm.auth,
            gravbay_core::AuthMethod::Telegram {
                target,
                ..
            } if target != gravbay_core::TelegramTarget::SavedMessages
        );
    let cb_edit_btn = cb;

    let mut trailing = div().flex_shrink_0().flex().items_center().gap(px(4.0));
    if selected && conn_state == BookmarkConnState::Idle {
        trailing = trailing.child(
            div()
                .id(SharedString::from(format!("bm-quick-edit-{}", bm.id)))
                .w(px(22.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .tooltip(move |w, cx| m3_tooltip(p, "Edit bookmark", None).build(w, cx))
                .on_click(move |_, w, cx| (cb_edit_btn.on_edit_id)(id_edit_btn.clone(), w, cx))
                .child(icon(IconName::Pencil, 12.0, p.text_muted)),
        );
    }
    match conn_state {
        BookmarkConnState::Connected { active } => {
            trailing = trailing.child(connected_badge(p, if active { "Active" } else { "Live" }));
        }
        BookmarkConnState::Disconnected => {
            trailing = trailing.child(disconnected_badge(p, "Offline"));
        }
        BookmarkConnState::Idle => {}
    }

    div()
        .id(SharedString::from(format!("bm-{}", bm.id)))
        .h(px(46.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(14.0))
        .bg(if active {
            p.secondary_container
        } else if selected {
            p.bg_pill_idle
        } else {
            transparent
        })
        .border_1()
        .border_color(if active {
            p.border_pill_active
        } else if selected {
            p.border
        } else {
            transparent
        })
        .hover(move |s| if highlighted { s } else { s.bg(p.bg_hover) })
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            (cb_click.on_select)(id_click.clone(), w, cx);
            if ev.click_count() >= 2 {
                (cb_click.on_connect)(id_click.clone(), w, cx);
            }
        })
        .context_menu(move |menu, _, _| {
            build_bookmark_menu(p, menu, id_menu.clone(), conn_state, show_access, cb_menu.clone())
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(30.0))
                        .h(px(30.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.0))
                        .bg(if connected {
                            p.primary_container
                        } else if disconnected {
                            p.error_container
                        } else {
                            p.bg_input
                        })
                        .child(protocol_glyph(
                            bm.protocol,
                            14.0,
                            if connected {
                                p.on_primary_container
                            } else if disconnected {
                                p.status_error
                            } else if highlighted {
                                p.text_primary
                            } else {
                                p.text_secondary
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(if connected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if highlighted {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                })
                                .truncate()
                                .child(bm.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.text_muted)
                                .truncate()
                                .child(subtitle),
                        ),
                ),
        )
        .child(trailing)
}

fn tiny_icon_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    tooltip: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .tooltip(move |w, cx| m3_tooltip(p, tooltip, None).build(w, cx))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(icon(glyph, 13.5, p.text_secondary))
}
