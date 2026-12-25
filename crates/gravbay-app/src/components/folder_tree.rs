//! Virtualized lazy-loaded Folder Tree renderer with disclosure chevrons and guides.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{
    div, px, rgba, uniform_list, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_core::{RemoteEntry, RemotePath};

use crate::components::chrome_ui::m3_tooltip_owned;
use crate::components::file_list_helpers::{
    format_modified, format_modified_full, COL_MODIFIED, COL_SIZE,
};
use crate::components::ArgCallback;
use crate::icons::{entry_icon, icon};
use crate::motion::animate_spin_icon;
use crate::state::tree::TreeRow;
use crate::theme::Palette;

type TreeMenuBuilder = Box<dyn Fn(PopupMenu, RemoteEntry) -> PopupMenu>;

/// Callbacks wired into the folder tree view.
pub struct FolderTreeCallbacks {
    pub on_toggle_expand: ArgCallback<RemotePath>,
    pub on_select: ArgCallback<RemoteEntry>,
    pub on_open: ArgCallback<RemoteEntry>,
    pub on_context_menu: TreeMenuBuilder,
}

/// Render the flattened, virtualized folder tree with aligned `Date modified` and `Size` columns.
pub fn render_folder_tree(
    p: Palette,
    rows: Arc<[TreeRow]>,
    selected_path: Option<&RemotePath>,
    row_height: f32,
    loading_root: bool,
    reduce_motion: bool,
    cb: FolderTreeCallbacks,
) -> impl IntoElement {
    let header = div()
        .w_full()
        .h(px(34.0))
        .px(px(21.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_muted)
        .child(div().flex_1().min_w(px(120.0)).child("Folder tree"))
        .child(
            div()
                .w(px(COL_MODIFIED))
                .flex_shrink_0()
                .child("Date modified"),
        )
        .child(
            div()
                .w(px(COL_SIZE))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .child("Size"),
        );

    let body = if loading_root {
        let badge = div()
            .w(px(48.0))
            .h(px(48.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(16.0))
            .bg(p.secondary_container)
            .child(animate_spin_icon(
                IconName::LoaderCircle,
                22.0,
                p.on_secondary_container,
                "tree-loading-spin",
                reduce_motion,
            ));
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .child(badge)
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(p.text_muted)
                    .child("Loading folder tree…"),
            )
            .into_any_element()
    } else if rows.is_empty() {
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .child(icon(IconName::FolderOpen, 24.0, p.text_muted))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_primary)
                    .child("Folder is empty"),
            )
            .into_any_element()
    } else {
        let count = rows.len();
        let selected_owned = selected_path.cloned();
        let on_toggle = Rc::new(cb.on_toggle_expand);
        let on_sel = Rc::new(cb.on_select);
        let on_open = Rc::new(cb.on_open);
        let on_ctx = Rc::new(cb.on_context_menu);

        div()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .pt(px(4.0))
            .child(
                uniform_list("gravbay-folder-tree", count, move |range, _, _| {
                    range
                        .map(|idx| {
                            let row = &rows[idx];
                            let selected = selected_owned.as_ref() == Some(&row.entry.path);
                            render_tree_row(
                                p,
                                idx,
                                row,
                                selected,
                                row_height,
                                on_toggle.clone(),
                                on_sel.clone(),
                                on_open.clone(),
                                on_ctx.clone(),
                            )
                        })
                        .collect()
                })
                .w_full()
                .h_full(),
            )
            .into_any_element()
    };

    div()
        .flex_1()
        .w_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(header)
        .child(body)
}

#[allow(clippy::too_many_arguments)]
fn render_tree_row(
    p: Palette,
    idx: usize,
    row: &TreeRow,
    selected: bool,
    row_height: f32,
    on_toggle: Rc<ArgCallback<RemotePath>>,
    on_sel: Rc<ArgCallback<RemoteEntry>>,
    on_open: Rc<ArgCallback<RemoteEntry>>,
    on_ctx: Rc<TreeMenuBuilder>,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    let entry = row.entry.clone();
    let is_dir = entry.is_dir();
    let (glyph, glyph_color) = entry_icon(&entry, p.folder_amber, p.text_secondary, p.primary);
    let mod_text = entry
        .modified
        .map(format_modified)
        .unwrap_or_else(|| "—".to_string());
    let mod_tip = entry.modified.map(format_modified_full);
    let size_text = if is_dir {
        "—".to_string()
    } else {
        entry
            .size
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string())
    };

    let indent_px = (row.depth.min(12) as f32) * 18.0;
    let path_toggle = entry.path.clone();
    let on_toggle_chev = on_toggle.clone();
    let chevron = if is_dir {
        let chev_glyph = if row.loading {
            IconName::LoaderCircle
        } else if row.expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        div()
            .id(SharedString::from(format!("tree-chev-{idx}")))
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on_toggle_chev(path_toggle.clone(), w, cx);
            })
            .child(icon(chev_glyph, 13.0, p.text_muted))
            .into_any_element()
    } else {
        div()
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .into_any_element()
    };

    let entry_sel = entry.clone();
    let entry_open = entry.clone();
    let entry_ctx = entry.clone();
    let path_dbl_toggle = entry.path.clone();
    let on_toggle_dbl = on_toggle.clone();

    let mut mod_cell = div()
        .id(SharedString::from(format!("tree-mod-{idx}")))
        .w(px(COL_MODIFIED))
        .flex_shrink_0()
        .overflow_hidden()
        .text_size(px(12.0))
        .text_color(if selected {
            p.on_secondary_container
        } else {
            p.text_secondary
        })
        .child(div().truncate().child(mod_text));
    if let Some(tip) = mod_tip {
        mod_cell = mod_cell.tooltip(move |w, cx| m3_tooltip_owned(p, tip.clone()).build(w, cx));
    }

    let inner = div()
        .id(SharedString::from(format!("tree-row-{idx}")))
        .w_full()
        .h(px(row_height))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .rounded(px(10.0))
        .bg(if selected {
            p.secondary_container
        } else {
            transparent
        })
        .border_1()
        .border_color(if selected {
            p.border_pill_active
        } else {
            transparent
        })
        .hover(move |s| if selected { s } else { s.bg(p.bg_hover) })
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            on_sel(entry_sel.clone(), w, cx);
            if ev.click_count() >= 2 {
                if entry_open.is_dir() {
                    on_toggle_dbl(path_dbl_toggle.clone(), w, cx);
                } else {
                    on_open(entry_open.clone(), w, cx);
                }
            }
        })
        .context_menu(move |menu, _, _| on_ctx(menu, entry_ctx.clone()))
        .child(
            div()
                .flex_1()
                .min_w(px(120.0))
                .overflow_hidden()
                .pl(px(indent_px))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(chevron)
                .child(div().flex_shrink_0().child(icon(glyph, 16.0, glyph_color)))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(if selected {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if selected {
                            p.on_secondary_container
                        } else {
                            p.text_primary
                        })
                        .truncate()
                        .child(entry.name.clone()),
                ),
        )
        .child(mod_cell)
        .child(
            div()
                .w(px(COL_SIZE))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_size(px(12.0))
                .text_color(if is_dir {
                    p.text_muted
                } else if selected {
                    p.on_secondary_container
                } else {
                    p.text_secondary
                })
                .child(size_text),
        );

    div().w_full().px(px(8.0)).child(inner)
}
