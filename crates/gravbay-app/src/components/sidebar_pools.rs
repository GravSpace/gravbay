//! Sidebar Storage Pools section rendered cleanly above Pinned bookmarks.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::StoragePool;

use crate::components::chrome_ui::m3_tooltip;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::theme::Palette;

/// Callbacks emitted by the sidebar Storage Pools section.
pub struct SidebarPoolsCallbacks {
    pub on_new_pool: UiCallback,
    pub on_open_pool: ArgCallback<String>,
    pub on_edit_pool: ArgCallback<String>,
}

/// Render the compact **Storage Pools** section (stays outside `sidebar.rs` to guard file size).
pub fn render_sidebar_pools(
    p: Palette,
    pools: &[StoragePool],
    active_pool_id: Option<&str>,
    group_encrypted: bool,
    cb: SidebarPoolsCallbacks,
) -> impl IntoElement {
    let cb = Rc::new(cb);
    let cb_new = cb.clone();

    let header = div()
        .mt(px(14.0))
        .pt(px(12.0))
        .mb(px(4.0))
        .px(px(10.0))
        .border_t_1()
        .border_color(p.border_subtle)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted)
                        .child("Storage Pools"),
                )
                .when_enc(group_encrypted, p),
        )
        .child(
            div()
                .id("pool-new")
                .w(px(22.0))
                .h(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .tooltip(move |w, cx| m3_tooltip(p, "New storage pool", None).build(w, cx))
                .on_click(move |_, w, cx| (cb_new.on_new_pool)(w, cx))
                .child(icon(IconName::Plus, 13.0, p.text_secondary)),
        );

    let mut list = div().flex().flex_col().gap(px(3.0));
    if pools.is_empty() {
        let cb_empty = cb.clone();
        list = list.child(
            div()
                .id("pool-empty-create")
                .mx(px(4.0))
                .px(px(10.0))
                .py(px(9.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .rounded(px(10.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| (cb_empty.on_new_pool)(w, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon(IconName::Database, 12.0, p.text_secondary))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .child("Create a pool"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.text_muted)
                        .child("Merge multiple accounts into one drive."),
                ),
        );
    } else {
        for pool in pools {
            let active = active_pool_id == Some(pool.id.as_str());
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

            list = list.child(
                div()
                    .id(SharedString::from(format!("pool-row-{}", pool.id)))
                    .mx(px(4.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(10.0))
                    .bg(if active { p.bg_selected } else { p.bg_pill_idle })
                    .hover(move |s| s.bg(p.bg_hover))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| (cb_open.on_open_pool)(pid_open.clone(), w, cx))
                    .child(
                        div()
                            .w(px(26.0))
                            .h(px(26.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.0))
                            .bg(p.secondary_container)
                            .child(icon(IconName::Database, 13.0, p.on_secondary_container)),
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
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text_primary)
                                    .truncate()
                                    .child(pool.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("pool-edit-{}", pool.id)))
                            .w(px(22.0))
                            .h(px(22.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .hover(move |s| s.bg(p.bg_selected))
                            .tooltip(move |w, cx| m3_tooltip(p, "Manage pool", None).build(w, cx))
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                (cb_edit.on_edit_pool)(pid_edit.clone(), w, cx);
                            })
                            .child(icon(IconName::SlidersHorizontal, 11.5, p.text_muted)),
                    ),
            );
        }
    }

    div().flex().flex_col().child(header).child(list)
}

trait EncChipExt: ParentElement + Sized {
    fn when_enc(self, active: bool, p: Palette) -> Self {
        if active {
            self.child(icon(IconName::Lock, 10.5, p.status_success))
        } else {
            self
        }
    }
}

impl<T: ParentElement + Sized> EncChipExt for T {}
