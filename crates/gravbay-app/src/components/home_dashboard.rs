//! Material You Home dashboard displaying KPI summary, active sessions, and server cards.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, img, px, AnyElement, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage,
};
use gravbay_core::{Bookmark, StoragePool};

use crate::components::chrome_ui::{connected_badge, disconnected_badge};
use crate::components::home_dashboard_cards::{
    kpi_card, protocol_breakdown, section_label, server_card, ResponsiveCardGrid,
};
use crate::components::home_dashboard_pools::render_home_pools_section;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, protocol_glyph, BRAND_LOGO_PATH};
use crate::state::tabs::{BookmarkConnState, SessionTab, TabConnState};
use crate::theme::Palette;

/// Summary metrics shown at the top of the Home dashboard.
pub struct DashboardStats<'a> {
    pub bookmarks: &'a [Bookmark],
    pub pools: &'a [StoragePool],
    pub pool_group_encrypted: bool,
    pub tabs: &'a [SessionTab],
    pub conn_states: &'a HashMap<String, BookmarkConnState>,
    pub active_transfers: usize,
    pub queued_transfers: usize,
    pub sidebar_open: bool,
}

/// Actions emitted by Home dashboard quick buttons and server cards.
pub struct DashboardCallbacks {
    pub on_new_bookmark: UiCallback,
    pub on_import_ssh: UiCallback,
    pub on_open_queue: UiCallback,
    pub on_new_pool: UiCallback,
    pub on_open_pool: ArgCallback<String>,
    pub on_edit_pool: ArgCallback<String>,
    pub on_connect: ArgCallback<String>,
    pub on_connect_new_tab: ArgCallback<String>,
    pub on_edit: ArgCallback<String>,
    pub on_switch_tab: ArgCallback<u64>,
}

/// Render the scrollable Material You Home dashboard (replaces empty table header).
pub fn render_home_dashboard(
    p: Palette,
    stats: DashboardStats<'_>,
    cb: DashboardCallbacks,
) -> impl IntoElement {
    let cb = Rc::new(cb);
    let open_sessions: Vec<&SessionTab> = stats
        .tabs
        .iter()
        .filter(|t| t.bookmark.is_some() && t.conn_state() != TabConnState::Idle)
        .collect();
    let live_count = open_sessions
        .iter()
        .filter(|t| t.conn_state() == TabConnState::Connected)
        .count();
    let dropped_count = open_sessions.len().saturating_sub(live_count);
    let proto_summary = protocol_breakdown(stats.bookmarks);
    let transfer_val = stats.active_transfers + stats.queued_transfers;
    let transfer_sub = if stats.active_transfers > 0 {
        format!(
            "{} active · {} queued",
            stats.active_transfers, stats.queued_transfers
        )
    } else if stats.queued_transfers > 0 {
        format!("{} queued", stats.queued_transfers)
    } else {
        "All idle".to_string()
    };

    let header = {
        let cb_new = cb.clone();
        let cb_imp = cb.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(38.0))
                            .h(px(38.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.0))
                            .bg(p.bg_surface)
                            .border_1()
                            .border_color(p.border_subtle)
                            .child(
                                img(BRAND_LOGO_PATH)
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text_primary)
                                    .child("Home"),
                            )
                            .child(div().text_size(px(12.5)).text_color(p.text_muted).child(
                                "Quick access to your servers, live sessions, and transfers.",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(header_btn(
                        p,
                        "dash-import",
                        IconName::KeyRound,
                        "Import SSH config",
                        false,
                        move |w, cx| (cb_imp.on_import_ssh)(w, cx),
                    ))
                    .child(header_btn(
                        p,
                        "dash-new",
                        IconName::Plus,
                        "New connection",
                        true,
                        move |w, cx| (cb_new.on_new_bookmark)(w, cx),
                    )),
            )
    };

    let cb_q = cb.clone();
    let kpis = div()
        .flex()
        .flex_wrap()
        .gap(px(12.0))
        .child(kpi_card(
            p,
            "kpi-servers",
            "Pinned servers",
            stats.bookmarks.len().to_string(),
            if proto_summary.is_empty() {
                "No bookmarks yet".to_string()
            } else {
                proto_summary
            },
            IconName::Server,
            p.primary,
            None,
        ))
        .child(kpi_card(
            p,
            "kpi-active",
            "Active sessions",
            live_count.to_string(),
            if dropped_count > 0 && live_count > 0 {
                format!("{live_count} live · {dropped_count} offline")
            } else if dropped_count > 0 {
                format!("{dropped_count} offline")
            } else if live_count == 0 {
                "Not connected".to_string()
            } else {
                "Live in open tabs".to_string()
            },
            IconName::Activity,
            if live_count > 0 {
                p.status_success
            } else if dropped_count > 0 {
                p.status_error
            } else {
                p.text_muted
            },
            None,
        ))
        .child(kpi_card(
            p,
            "kpi-transfers",
            "Transfers",
            transfer_val.to_string(),
            transfer_sub,
            IconName::ArrowUpDown,
            if stats.active_transfers > 0 {
                p.signal_amber
            } else {
                p.text_secondary
            },
            Some(Box::new(move |w, cx| (cb_q.on_open_queue)(w, cx))),
        ))
        .child(kpi_card(
            p,
            "kpi-pools",
            "Storage pools",
            stats.pools.len().to_string(),
            if stats.pools.is_empty() {
                "Combine drives".to_string()
            } else if stats.pool_group_encrypted {
                "Group encrypted".to_string()
            } else {
                "Not encrypted".to_string()
            },
            IconName::Database,
            if stats.pool_group_encrypted && !stats.pools.is_empty() {
                p.status_success
            } else {
                p.primary
            },
            None,
        ));

    let mut content = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(header)
        .child(kpis);

    if !open_sessions.is_empty() {
        let mut session_cards: Vec<AnyElement> = Vec::with_capacity(open_sessions.len());
        for tab in open_sessions {
            let Some(bm) = &tab.bookmark else {
                continue;
            };
            let is_live = tab.conn_state() == TabConnState::Connected;
            let border = if is_live {
                p.border_pill_active
            } else if p.is_dark {
                gpui_kit::rgba(0xFFB4AB44)
            } else {
                gpui_kit::rgba(0xBA1A1A36)
            };
            let tab_id = tab.id;
            let cb_sw = cb.clone();
            session_cards.push(
                div()
                    .id(SharedString::from(format!("dash-sess-{tab_id}")))
                    .w_full()
                    .min_w(px(0.0))
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .rounded(px(16.0))
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(border)
                    .hover(move |s| s.bg(p.bg_hover))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| (cb_sw.on_switch_tab)(tab_id, w, cx))
                    .child(
                        div()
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
                                    .child(protocol_glyph(
                                        bm.protocol,
                                        15.0,
                                        if is_live { p.primary } else { p.status_error },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text_primary)
                                            .truncate()
                                            .child(bm.name.clone()),
                                    ),
                            )
                            .child(if is_live {
                                connected_badge(p, "Live").into_any_element()
                            } else {
                                disconnected_badge(p, "Offline").into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .truncate()
                            .child(format!("Path: {}", tab.browser.current_path)),
                    )
                    .into_any_element(),
            );
        }
        content = content
            .child(section_label(p, "Active sessions"))
            .child(ResponsiveCardGrid::new(
                session_cards,
                260.0,
                10.0,
                5,
                stats.sidebar_open,
            ));
    }

    content = content
        .child(render_home_pools_section(
            p,
            stats.pools,
            stats.pool_group_encrypted,
            stats.sidebar_open,
            cb.clone(),
        ))
        .child(section_label(p, "Server connections"));
    if stats.bookmarks.is_empty() {
        let cb_empty = cb.clone();
        content = content.child(
            div()
                .p(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .rounded(px(18.0))
                .bg(p.bg_surface)
                .border_1()
                .border_color(p.border_subtle)
                .child(icon(IconName::HardDrive, 26.0, p.text_muted))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child("No servers added yet"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_muted)
                        .child("Create a bookmark or import hosts from ~/.ssh/config."),
                )
                .child(header_btn(
                    p,
                    "dash-empty-new",
                    IconName::Plus,
                    "Add first server",
                    false,
                    move |w, cx| (cb_empty.on_new_bookmark)(w, cx),
                )),
        );
    } else {
        let mut server_cards: Vec<AnyElement> = Vec::with_capacity(stats.bookmarks.len());
        for bm in stats.bookmarks {
            let conn_state = stats
                .conn_states
                .get(&bm.id)
                .copied()
                .unwrap_or(BookmarkConnState::Idle);
            server_cards.push(server_card(p, bm, conn_state, cb.clone()).into_any_element());
        }
        content = content.child(ResponsiveCardGrid::new(
            server_cards,
            272.0,
            12.0,
            5,
            stats.sidebar_open,
        ));
    }

    div()
        .id("home-dashboard-scroll")
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(28.0))
        .py(px(24.0))
        .child(content)
}

fn header_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let fg = if primary {
        p.on_primary
    } else {
        p.text_primary
    };
    div()
        .id(id)
        .h(px(32.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .bg(if primary { p.primary } else { p.bg_pill_idle })
        .border_1()
        .border_color(if primary { p.primary } else { p.border_subtle })
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| {
            if primary {
                s.opacity(0.92)
            } else {
                s.bg(p.bg_hover)
            }
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(icon(glyph, 14.0, fg))
        .child(label)
}
