//! Card, KPI, and protocol-summary helpers for `home_dashboard`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};
use gravbay_core::{Bookmark, ProtocolKind};

use crate::components::chrome_ui::{connected_badge, disconnected_badge};
use crate::components::home_dashboard::DashboardCallbacks;
use crate::components::sidebar_helpers::bookmark_subtitle;
use crate::components::UiCallback;
use crate::icons::{icon, protocol_glyph};
use crate::state::tabs::BookmarkConnState;
use crate::theme::Palette;

pub(crate) fn section_label(p: Palette, title: &'static str) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text_secondary)
        .child(title)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn kpi_card(
    p: Palette,
    id: &'static str,
    label: &'static str,
    value: String,
    subtitle: String,
    glyph: IconName,
    glyph_color: gpui_kit::Rgba,
    on_click: Option<UiCallback>,
) -> impl IntoElement {
    let mut card = div()
        .id(id)
        .flex_1()
        .min_w(px(180.0))
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .rounded(px(18.0))
        .bg(p.bg_surface)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted)
                        .child(label),
                )
                .child(icon(glyph, 15.0, glyph_color)),
        )
        .child(
            div()
                .text_size(px(24.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child(value),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .truncate()
                .child(subtitle),
        );
    if let Some(cb) = on_click {
        card = card
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| cb(w, cx));
    }
    card
}

pub(crate) fn server_card(
    p: Palette,
    bm: &Bookmark,
    conn_state: BookmarkConnState,
    cb: Rc<DashboardCallbacks>,
) -> impl IntoElement {
    let is_live = conn_state.is_connected();
    let is_dropped = conn_state.is_disconnected();
    let id_conn = bm.id.clone();
    let id_tab = bm.id.clone();
    let id_edit = bm.id.clone();
    let cb_conn = cb.clone();
    let cb_tab = cb.clone();
    let cb_edit = cb;
    let subtitle = bookmark_subtitle(bm);
    let border = if is_live {
        p.border_pill_active
    } else if is_dropped {
        if p.is_dark {
            gpui_kit::rgba(0xFFB4AB44)
        } else {
            gpui_kit::rgba(0xBA1A1A36)
        }
    } else {
        p.border_subtle
    };

    div()
        .w_full()
        .min_w(px(0.0))
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .rounded(px(18.0))
        .bg(p.bg_surface)
        .border_1()
        .border_color(border)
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
                        .gap(px(10.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .w(px(34.0))
                                .h(px(34.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(10.0))
                                .bg(if is_live {
                                    p.primary_container
                                } else if is_dropped {
                                    p.error_container
                                } else {
                                    p.bg_input
                                })
                                .child(protocol_glyph(
                                    bm.protocol,
                                    16.0,
                                    if is_live {
                                        p.on_primary_container
                                    } else if is_dropped {
                                        p.status_error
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
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .truncate()
                                        .child(bm.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.text_muted)
                                        .truncate()
                                        .child(subtitle),
                                ),
                        ),
                )
                .child(match conn_state {
                    BookmarkConnState::Connected { .. } => {
                        connected_badge(p, "Live").into_any_element()
                    }
                    BookmarkConnState::Disconnected => {
                        disconnected_badge(p, "Offline").into_any_element()
                    }
                    BookmarkConnState::Idle => div().into_any_element(),
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(card_action_btn(
                    p,
                    SharedString::from(format!("dc-conn-{}", bm.id)),
                    match conn_state {
                        BookmarkConnState::Connected { .. } => "Open",
                        BookmarkConnState::Disconnected => "Reconnect",
                        BookmarkConnState::Idle => "Connect",
                    },
                    true,
                    move |w, cx| (cb_conn.on_connect)(id_conn.clone(), w, cx),
                ))
                .child(card_action_btn(
                    p,
                    SharedString::from(format!("dc-tab-{}", bm.id)),
                    "New tab",
                    false,
                    move |w, cx| (cb_tab.on_connect_new_tab)(id_tab.clone(), w, cx),
                ))
                .child(card_action_btn(
                    p,
                    SharedString::from(format!("dc-edit-{}", bm.id)),
                    "Edit",
                    false,
                    move |w, cx| (cb_edit.on_edit)(id_edit.clone(), w, cx),
                )),
        )
}

fn card_action_btn(
    p: Palette,
    id: SharedString,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(11.0))
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(if primary {
            p.secondary_container
        } else {
            p.bg_pill_idle
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if primary {
            p.on_secondary_container
        } else {
            p.text_secondary
        })
        .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

pub(crate) fn protocol_breakdown(bookmarks: &[Bookmark]) -> String {
    let mut sftp = 0_usize;
    let mut s3 = 0_usize;
    let mut ftp = 0_usize;
    let mut webdav = 0_usize;
    let mut telegram = 0_usize;
    let mut gdrive = 0_usize;
    let mut local = 0_usize;
    for b in bookmarks {
        match b.protocol {
            ProtocolKind::Sftp => sftp += 1,
            ProtocolKind::S3 => s3 += 1,
            ProtocolKind::Ftp | ProtocolKind::Ftps => ftp += 1,
            ProtocolKind::WebDav => webdav += 1,
            ProtocolKind::Telegram => telegram += 1,
            ProtocolKind::GoogleDrive => gdrive += 1,
            ProtocolKind::Local => local += 1,
        }
    }
    let mut parts = Vec::new();
    if sftp > 0 {
        parts.push(format!("{sftp} SFTP"));
    }
    if s3 > 0 {
        parts.push(format!("{s3} S3"));
    }
    if ftp > 0 {
        parts.push(format!("{ftp} FTP"));
    }
    if webdav > 0 {
        parts.push(format!("{webdav} WebDAV"));
    }
    if telegram > 0 {
        parts.push(format!("{telegram} Telegram"));
    }
    if gdrive > 0 {
        parts.push(format!("{gdrive} GDrive"));
    }
    if local > 0 {
        parts.push(format!("{local} Local"));
    }
    parts.join(" · ")
}

const SIDEBAR_WIDTH: f32 = 232.0;
const DASHBOARD_PAD_X: f32 = 56.0;

pub(crate) fn compute_grid_cols(pane_w: f32, min_col_w: f32, gap: f32, max_cols: usize) -> usize {
    if max_cols <= 1 || min_col_w <= 0.0 {
        return 1;
    }
    let raw = ((pane_w.max(0.0) + gap) / (min_col_w + gap)).floor() as usize;
    raw.clamp(1, max_cols)
}

#[derive(IntoElement)]
pub(crate) struct ResponsiveCardGrid {
    items: Vec<AnyElement>,
    min_col_w: f32,
    gap: f32,
    max_cols: usize,
    sidebar_open: bool,
}

impl ResponsiveCardGrid {
    pub(crate) fn new(
        items: Vec<AnyElement>,
        min_col_w: f32,
        gap: f32,
        max_cols: usize,
        sidebar_open: bool,
    ) -> Self {
        Self {
            items,
            min_col_w,
            gap,
            max_cols,
            sidebar_open,
        }
    }
}

impl RenderOnce for ResponsiveCardGrid {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let view_w = f32::from(window.viewport_size().width);
        let sidebar_w = if self.sidebar_open {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let pane_w = (view_w - sidebar_w - DASHBOARD_PAD_X).max(0.0);
        let cols = compute_grid_cols(pane_w, self.min_col_w, self.gap, self.max_cols);

        let mut grid = div().w_full().flex().flex_col().gap(px(self.gap));
        let mut iter = self.items.into_iter();
        loop {
            let mut row = div().w_full().flex().gap(px(self.gap));
            let mut count = 0;
            for item in iter.by_ref().take(cols) {
                row = row.child(div().flex_1().min_w(px(0.0)).child(item));
                count += 1;
            }
            if count == 0 {
                break;
            }
            for _ in count..cols {
                row = row.child(div().flex_1().min_w(px(0.0)));
            }
            grid = grid.child(row);
        }
        grid
    }
}

#[cfg(test)]
mod tests {
    use super::compute_grid_cols;

    #[test]
    fn compute_grid_cols_scales_and_clamps() {
        assert_eq!(compute_grid_cols(260.0, 272.0, 12.0, 5), 1);
        assert_eq!(compute_grid_cols(600.0, 272.0, 12.0, 5), 2);
        assert_eq!(compute_grid_cols(900.0, 272.0, 12.0, 5), 3);
        assert_eq!(compute_grid_cols(1224.0, 272.0, 12.0, 5), 4);
        assert_eq!(compute_grid_cols(1600.0, 272.0, 12.0, 5), 5);
        assert_eq!(compute_grid_cols(2560.0, 272.0, 12.0, 5), 5);
    }
}
