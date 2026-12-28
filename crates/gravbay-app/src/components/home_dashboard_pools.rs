//! Storage Pools section and cards for the Material You Home dashboard.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::StoragePool;

use crate::components::home_dashboard::DashboardCallbacks;
use crate::components::home_dashboard_cards::{section_label, ResponsiveCardGrid};
use crate::icons::icon;
use crate::theme::Palette;

/// Render the Storage Pools section between Active sessions and Server connections.
pub(crate) fn render_home_pools_section(
    p: Palette,
    pools: &[StoragePool],
    group_encrypted: bool,
    sidebar_open: bool,
    cb: Rc<DashboardCallbacks>,
) -> impl IntoElement {
    let cb_new = cb.clone();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(section_label(p, "Storage Pools"))
        .child(
            div()
                .id("dash-new-pool")
                .h(px(28.0))
                .px(px(12.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded(px(999.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_primary)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| (cb_new.on_new_pool)(w, cx))
                .child(icon(IconName::Plus, 13.0, p.text_secondary))
                .child("New pool"),
        );

    let body = if pools.is_empty() {
        let cb_empty = cb.clone();
        div()
            .p(px(20.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .rounded(px(18.0))
            .bg(p.bg_surface)
            .border_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.0))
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
                            .rounded(px(12.0))
                            .bg(p.secondary_container)
                            .child(icon(IconName::Database, 18.0, p.on_secondary_container)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text_primary)
                                    .child("Unify multiple drives into one"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.text_muted)
                                    .child(
                                        "Combine Google Drive, S3, SFTP, WebDAV, or Telegram accounts into a single virtual folder with optional shared encryption.",
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .id("dash-empty-new-pool")
                    .h(px(32.0))
                    .px(px(14.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(999.0))
                    .bg(p.secondary_container)
                    .border_1()
                    .border_color(p.border_pill_active)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.on_secondary_container)
                    .hover(move |s| s.opacity(0.9))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| (cb_empty.on_new_pool)(w, cx))
                    .child(icon(IconName::Plus, 13.5, p.on_secondary_container))
                    .child("Create storage pool"),
            )
            .into_any_element()
    } else {
        let pool_cards: Vec<AnyElement> = pools
            .iter()
            .map(|pool| pool_card(p, pool, group_encrypted, cb.clone()).into_any_element())
            .collect();
        ResponsiveCardGrid::new(pool_cards, 260.0, 12.0, 5, sidebar_open).into_any_element()
    };

    div().flex().flex_col().gap(px(10.0)).child(header).child(body)
}

fn pool_card(
    p: Palette,
    pool: &StoragePool,
    group_encrypted: bool,
    cb: Rc<DashboardCallbacks>,
) -> impl IntoElement {
    let pid_open = pool.id.clone();
    let pid_edit = pool.id.clone();
    let cb_open = cb.clone();
    let cb_edit = cb.clone();
    let subtitle = format!(
        "{} storage{} · {}",
        pool.members.len(),
        if pool.members.len() == 1 { "" } else { "s" },
        pool.routing.label()
    );

    div()
        .id(SharedString::from(format!("dash-pool-{}", pool.id)))
        .w_full()
        .min_w(px(0.0))
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .rounded(px(16.0))
        .bg(p.bg_surface)
        .border_1()
        .border_color(p.border_subtle)
        .hover(move |s| s.bg(p.bg_hover))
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
                        .gap(px(9.0))
                        .min_w(px(0.0))
                        .child(
                            div()
                                .w(px(30.0))
                                .h(px(30.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(9.0))
                                .bg(p.secondary_container)
                                .child(icon(IconName::Database, 14.0, p.on_secondary_container)),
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
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .truncate()
                                        .child(pool.name.clone()),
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
                .child(if group_encrypted {
                    div()
                        .h(px(20.0))
                        .px(px(7.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .rounded(px(999.0))
                        .bg(p.bg_pill_idle)
                        .border_1()
                        .border_color(p.border_subtle)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.status_success)
                        .child(icon(IconName::Lock, 10.0, p.status_success))
                        .child("Encrypted")
                        .into_any_element()
                } else {
                    div().into_any_element()
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(pool_action_btn(
                    p,
                    SharedString::from(format!("dash-pool-open-{}", pool.id)),
                    "Open",
                    true,
                    move |w, cx| (cb_open.on_open_pool)(pid_open.clone(), w, cx),
                ))
                .child(pool_action_btn(
                    p,
                    SharedString::from(format!("dash-pool-edit-{}", pool.id)),
                    "Manage",
                    false,
                    move |w, cx| (cb_edit.on_edit_pool)(pid_edit.clone(), w, cx),
                )),
        )
}

fn pool_action_btn(
    p: Palette,
    id: SharedString,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let fg = if primary {
        p.on_secondary_container
    } else {
        p.text_primary
    };
    div()
        .id(id)
        .h(px(26.0))
        .px(px(11.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(if primary {
            p.secondary_container
        } else {
            p.bg_pill_idle
        })
        .border_1()
        .border_color(if primary {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| {
            if primary {
                s.opacity(0.9)
            } else {
                s.bg(p.bg_hover)
            }
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}
