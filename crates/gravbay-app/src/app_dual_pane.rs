//! Side-by-side Dual-Pane browser panel renderer (`F8` / `N6`).

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_core::EntryKind;

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::icons::icon;
use crate::theme::Palette;

impl GravbayApp {
    /// Render the secondary browser pane when `dual_pane_open` is active.
    pub(crate) fn build_dual_pane_slot(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.dual_pane_open {
            return None;
        }
        let active_id = self.tabs.active_id();
        let target_tab = self
            .dual_tab_id
            .filter(|&id| id != active_id)
            .and_then(|id| self.tabs.by_id(id));

        let header = div()
            .h(px(40.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .border_b_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w(px(0.0))
                    .child(icon(IconName::Rows2, 14.0, p.accent))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_primary)
                            .truncate()
                            .child(
                                target_tab
                                    .and_then(|t| t.bookmark.as_ref().map(|b| b.name.clone()))
                                    .unwrap_or_else(|| "Dual pane".to_string()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(mini_pill(
                        p,
                        "dp-tab",
                        "Tab ↻",
                        on_view(cx, |this, _, cx| this.cycle_dual_pane_tab(cx)),
                    ))
                    .child(mini_pill(
                        p,
                        "dp-swap",
                        "⇄",
                        on_view(cx, |this, _, cx| this.swap_dual_panes(cx)),
                    ))
                    .child(mini_pill(
                        p,
                        "dp-copy-left",
                        "←",
                        on_view(cx, |this, _, cx| this.copy_dual_pane_to_active(cx)),
                    ))
                    .child(mini_pill(
                        p,
                        "dp-copy",
                        "→",
                        on_view(cx, |this, _, cx| this.copy_selected_to_dual_pane(cx)),
                    ))
                    .child(mini_pill(
                        p,
                        "dp-sync",
                        "Sync",
                        on_view(cx, |this, _, cx| this.open_folder_sync_modal(cx)),
                    ))
                    .child(mini_pill(
                        p,
                        "dp-close",
                        "Close",
                        on_view(cx, |this, _, cx| this.toggle_dual_pane(cx)),
                    )),
            );

        let body = match target_tab {
            Some(tab) if tab.fs.is_some() => {
                let target_id = tab.id;
                let parent = tab.browser.current_path.parent();
                let mut rows = div()
                    .id("dp-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p(px(6.0))
                    .gap(px(2.0));
                if let Some(up_path) = parent {
                    let on_up = on_view_arg(cx, move |this, path, _, cx| {
                        this.navigate_dual_tab(target_id, path, cx);
                    });
                    rows = rows.child(
                        div()
                            .id("dp-up")
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.bg_hover))
                            .text_size(px(12.0))
                            .text_color(p.text_secondary)
                            .on_click(move |_, w, cx| on_up(up_path.clone(), w, cx))
                            .child(".. (Parent folder)"),
                    );
                }
                let on_nav = std::rc::Rc::new(on_view_arg(cx, move |this, p_nav, _, cx| {
                    this.navigate_dual_tab(target_id, p_nav, cx);
                }));
                let on_sel = std::rc::Rc::new(on_view_arg(cx, move |this, entry, _, cx| {
                    if let Some(t) = this.tabs.by_id_mut(target_id) {
                        t.browser.select_entry(entry);
                        cx.notify();
                    }
                }));
                let selected_path = tab
                    .browser
                    .selected_entry()
                    .map(|e| e.path.as_str().to_string());
                let total_visible = tab.browser.visible_indices.len();
                let limit = self.dual_pane_limit.max(500);
                for (i, &raw) in tab.browser.visible_indices.iter().take(limit).enumerate() {
                    let Some(entry) = tab.browser.entries.get(raw) else {
                        continue;
                    };
                    let is_dir = entry.kind == EntryKind::Directory;
                    let is_sel = selected_path.as_deref() == Some(entry.path.as_str());
                    let meta = entry
                        .size
                        .map(format_bytes)
                        .unwrap_or_else(|| if is_dir { "Folder".into() } else { "—".into() });
                    let mut row = div()
                        .id(SharedString::from(format!("dp-row-{i}")))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(if is_sel { p.bg_selected } else { p.bg_pane })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.bg_hover));
                    let entry_sel = entry.clone();
                    let on_sel = std::rc::Rc::clone(&on_sel);
                    if is_dir {
                        let path = entry.path.clone();
                        let on_nav = std::rc::Rc::clone(&on_nav);
                        row = row.on_click(move |_, w, cx| {
                            on_sel(entry_sel.clone(), w, cx);
                            on_nav(path.clone(), w, cx);
                        });
                    } else {
                        row = row.on_click(move |_, w, cx| {
                            on_sel(entry_sel.clone(), w, cx);
                        });
                    }
                    rows = rows.child(
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .min_w(px(0.0))
                                .child(icon(
                                    if is_dir {
                                        IconName::Folder
                                    } else {
                                        IconName::FileText
                                    },
                                    13.5,
                                    if is_dir { p.folder_amber } else { p.text_muted },
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(p.text_primary)
                                        .truncate()
                                        .child(entry.name.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .text_color(p.text_muted)
                                .child(meta),
                        ),
                    );
                }
                if total_visible > limit {
                    let remaining = total_visible - limit;
                    let on_more = on_view(cx, |this, _, cx| {
                        this.dual_pane_limit = this.dual_pane_limit.saturating_add(500);
                        cx.notify();
                    });
                    rows = rows.child(
                        div()
                            .id("dp-show-more")
                            .mt(px(4.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(p.bg_pill_idle)
                            .border_1()
                            .border_color(p.border_subtle)
                            .text_size(px(11.0))
                            .text_color(p.text_secondary)
                            .text_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                            .on_click(move |_, w, cx| on_more(w, cx))
                            .child(format!(
                                "Showing {limit} of {total_visible} — Show {} more",
                                remaining.min(500)
                            )),
                    );
                }
                rows.into_any_element()
            }
            _ => div()
                .flex_1()
                .p(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child("Open and connect a second tab (e.g. Local Folder or another server) to browse side-by-side.")
                .into_any_element(),
        };

        Some(
            div()
                .w(px(360.0))
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(p.bg_pane)
                .border_l_1()
                .border_color(p.border_subtle)
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }
}

fn mini_pill(
    p: Palette,
    id: &'static str,
    label: &'static str,
    on_click: crate::components::UiCallback,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}
