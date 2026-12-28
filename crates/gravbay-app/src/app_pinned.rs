//! Per-bookmark pinned favorite folders strip and quick-toggle helpers (`N2`).

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use gravbay_core::RemotePath;

use crate::app::{on_view_arg, GravbayApp};
use crate::app_ops::spawn_list_dir;
use crate::icons::icon;
use crate::state::Toast;
use crate::theme::Palette;

impl GravbayApp {
    /// Pin or unpin `path` on the active tab's bookmark and persist config.
    pub(crate) fn toggle_pin_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(bm_id) = self.tabs.active().bookmark.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        let norm = path.trim().to_string();
        if norm.is_empty() {
            return;
        }
        let mut pinned = false;
        if let Some(bm) = self
            .bookmarks
            .config
            .bookmarks
            .iter_mut()
            .find(|b| b.id == bm_id)
        {
            if let Some(pos) = bm.pinned_paths.iter().position(|p| p == &norm) {
                bm.pinned_paths.remove(pos);
            } else {
                bm.pinned_paths.push(norm.clone());
                bm.pinned_paths.truncate(12);
                pinned = true;
            }
            let updated = bm.pinned_paths.clone();
            if let Some(tab_bm) = self.tabs.active_mut().bookmark.as_mut() {
                tab_bm.pinned_paths = updated;
            }
        }
        let _ = self.bookmarks.save();
        self.show_toast(Toast::info(if pinned {
            format!("Pinned {norm}")
        } else {
            format!("Unpinned {norm}")
        }));
        cx.notify();
    }

    /// Render a compact horizontal chip bar for pinned favorite folders on the active bookmark.
    pub(crate) fn build_pinned_paths_bar(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab = self.tabs.active();
        tab.fs.as_ref()?;
        let pinned = tab.bookmark.as_ref()?.pinned_paths.clone();
        if pinned.is_empty() {
            return None;
        }
        let current = tab.browser.current_path.as_str().to_string();
        let mut row = div()
            .px(px(12.0))
            .py(px(4.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.0))
            .bg(p.bg_window)
            .border_b_1()
            .border_color(p.border_subtle)
            .child(icon(IconName::Star, 11.5, p.text_muted));

        for (idx, path_str) in pinned.into_iter().enumerate() {
            let active = path_str == current;
            let nav_target = path_str.clone();
            let label = if path_str == "/" {
                "/".to_string()
            } else {
                path_str
                    .rsplit('/')
                    .find(|s| !s.is_empty())
                    .unwrap_or(&path_str)
                    .to_string()
            };
            let on_jump = on_view_arg(cx, move |this, target: String, _, cx| {
                if let Ok(rp) = RemotePath::parse(&target) {
                    spawn_list_dir(this, rp, true, cx);
                }
            });
            row = row.child(
                div()
                    .id(SharedString::from(format!("pin-chip-{idx}")))
                    .h(px(22.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(999.0))
                    .bg(if active {
                        p.primary_container
                    } else {
                        p.bg_pill_idle
                    })
                    .border_1()
                    .border_color(p.border_subtle)
                    .text_size(px(11.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        p.on_primary_container
                    } else {
                        p.text_secondary
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.bg_hover))
                    .on_click(move |_, w, cx| on_jump(nav_target.clone(), w, cx))
                    .child(label),
            );
        }
        Some(row.into_any_element())
    }
}
