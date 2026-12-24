//! Virtualized file table (`uniform_list`) with razor-aligned columns and responsive hiding.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::{
    div, px, rgba, uniform_list, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_core::RemoteEntry;

use crate::components::chrome_ui::m3_tooltip_owned;
use crate::components::file_list_helpers::{
    entry_type_label, format_modified, format_modified_full, ColumnVisibility, COL_GAP,
    COL_MODIFIED, COL_PERMS, COL_SIZE, COL_TYPE,
};
use crate::icons::{entry_icon, icon};
use crate::motion::{animate_row_highlight, animate_spin_icon};
use crate::state::{BrowserState, SortColumn, SortOrder};
use crate::theme::Palette;

/// Render sortable column headers + virtualized rows aligned to identical horizontal insets.
#[allow(clippy::too_many_arguments)]
pub fn render_file_list(
    p: Palette,
    browser: &BrowserState,
    connected: bool,
    row_height: f32,
    preview_open: bool,
    preview_expanded: bool,
    reduce_motion: bool,
    on_sort: impl Fn(SortColumn, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_select: impl Fn(usize, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_open: impl Fn(usize, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_context_menu: impl Fn(PopupMenu, usize, RemoteEntry) -> PopupMenu + 'static,
) -> impl IntoElement {
    let cols = ColumnVisibility::for_preview(preview_open, preview_expanded);
    let header = render_header(p, browser.sort_column, browser.sort_order, cols, on_sort);

    let body = if !connected {
        render_empty(
            p,
            IconName::HardDrive,
            "Connect to a server",
            "Select a pinned bookmark in the sidebar or press + to add one.",
            false,
            reduce_motion,
        )
        .into_any_element()
    } else if browser.loading {
        render_empty(
            p,
            IconName::LoaderCircle,
            "Loading directory",
            "Fetching remote entries in the background.",
            true,
            reduce_motion,
        )
        .into_any_element()
    } else if browser.visible_indices.is_empty() {
        render_empty(
            p,
            IconName::FolderOpen,
            "Folder is empty",
            "No entries match the current filter or hidden-file setting.",
            false,
            reduce_motion,
        )
        .into_any_element()
    } else {
        let count = browser.visible_indices.len();
        let highlight = browser.active_highlight().map(|(p, seq)| (p.clone(), seq));
        let rows: Vec<(RemoteEntry, bool, Option<u64>)> = browser
            .visible_indices
            .iter()
            .enumerate()
            .map(|(vis_idx, &raw_idx)| {
                let entry = browser.entries[raw_idx].clone();
                let hl = highlight
                    .as_ref()
                    .filter(|(hp, _)| hp == &entry.path)
                    .map(|(_, seq)| *seq);
                (entry, browser.selected_index == Some(vis_idx), hl)
            })
            .collect();
        let on_sel = std::rc::Rc::new(on_select);
        let on_op = std::rc::Rc::new(on_open);
        let on_ctx = std::rc::Rc::new(on_context_menu);

        div()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .pt(px(4.0))
            .child(
                uniform_list("gravbay-file-list", count, move |range, _, _| {
                    range
                        .map(|idx| {
                            let (entry, selected, hl_seq) = &rows[idx];
                            let entry_menu = entry.clone();
                            let sel_cb = on_sel.clone();
                            let op_cb = on_op.clone();
                            let ctx_cb = on_ctx.clone();
                            render_row(
                                p,
                                idx,
                                entry,
                                *selected,
                                *hl_seq,
                                reduce_motion,
                                row_height,
                                cols,
                                move |ev, w, cx| {
                                    sel_cb(idx, w, cx);
                                    if ev.click_count() >= 2 {
                                        op_cb(idx, w, cx);
                                    }
                                },
                                move |menu| ctx_cb(menu, idx, entry_menu.clone()),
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

fn render_header(
    p: Palette,
    active_col: SortColumn,
    order: SortOrder,
    cols: ColumnVisibility,
    on_sort: impl Fn(SortColumn, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let cb = std::rc::Rc::new(on_sort);
    let col_btn = |id: &'static str,
                   label: &'static str,
                   col: SortColumn,
                   width: Option<f32>,
                   align_right: bool| {
        let is_active = active_col == col;
        let cb_c = cb.clone();
        let mut el = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(4.0))
            .overflow_hidden()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if is_active {
                p.text_primary
            } else {
                p.text_muted
            })
            .hover(move |s| s.text_color(p.text_primary))
            .cursor_pointer()
            .on_click(move |_, w, cx| cb_c(col, w, cx))
            .child(div().truncate().child(label));
        if align_right {
            el = el.justify_end();
        }
        if is_active {
            el = el.child(div().flex_shrink_0().child(icon(
                match order {
                    SortOrder::Asc => IconName::ChevronUp,
                    SortOrder::Desc => IconName::ChevronDown,
                },
                12.0,
                p.primary,
            )));
        }
        if let Some(w) = width {
            el.w(px(w)).flex_shrink_0()
        } else {
            el.flex_1().min_w(px(120.0))
        }
    };

    let mut header = div()
        .w_full()
        .h(px(34.0))
        .px(px(21.0)) // Matches row gutter (8) + inner padding (12) + row border (1).
        .flex()
        .items_center()
        .gap(px(COL_GAP))
        .border_b_1()
        .border_color(p.border_subtle)
        .child(col_btn("sort-name", "Name", SortColumn::Name, None, false))
        .child(col_btn(
            "sort-mod",
            "Date modified",
            SortColumn::Modified,
            Some(COL_MODIFIED),
            false,
        ));
    if cols.show_type {
        header = header.child(
            div()
                .w(px(COL_TYPE))
                .flex_shrink_0()
                .overflow_hidden()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .truncate()
                .child("Type"),
        );
    }
    if cols.show_perms {
        header = header.child(col_btn(
            "sort-perm",
            "Permissions",
            SortColumn::Permissions,
            Some(COL_PERMS),
            false,
        ));
    }
    header.child(col_btn(
        "sort-size",
        "Size",
        SortColumn::Size,
        Some(COL_SIZE),
        true,
    ))
}

#[allow(clippy::too_many_arguments)]
fn render_row(
    p: Palette,
    idx: usize,
    entry: &RemoteEntry,
    selected: bool,
    hl_seq: Option<u64>,
    reduce_motion: bool,
    row_height: f32,
    cols: ColumnVisibility,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_context_menu: impl Fn(PopupMenu) -> PopupMenu + 'static,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    let (glyph, glyph_color) = entry_icon(entry, p.folder_amber, p.text_secondary, p.primary);
    let size_text = if entry.is_dir() {
        "—".to_string()
    } else {
        entry
            .size
            .map(format_bytes)
            .unwrap_or_else(|| "—".to_string())
    };
    let mod_text = entry
        .modified
        .map(format_modified)
        .unwrap_or_else(|| "—".to_string());
    let mod_tooltip = entry.modified.map(format_modified_full);
    let perm_text = entry
        .permissions
        .map(|perm| perm.format_symbolic(entry.kind))
        .unwrap_or_else(|| "—".to_string());
    let kind_text = entry_type_label(entry);

    let mut inner = div()
        .id(SharedString::from(format!("row-{idx}")))
        .w_full()
        .h(px(row_height))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(COL_GAP))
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
        .on_click(on_click)
        .context_menu(move |menu, _, _| on_context_menu(menu))
        .child(
            div()
                .flex_1()
                .min_w(px(120.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(10.0))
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
        .child(meta_cell_tooltip(
            idx,
            COL_MODIFIED,
            mod_text,
            mod_tooltip,
            false,
            if selected {
                p.on_secondary_container
            } else {
                p.text_secondary
            },
            p,
        ));

    if cols.show_type {
        inner = inner.child(meta_cell(COL_TYPE, kind_text, false, p.text_muted));
    }
    if cols.show_perms {
        inner = inner.child(meta_cell(COL_PERMS, perm_text, false, p.text_muted));
    }
    inner = inner.child(meta_cell(
        COL_SIZE,
        size_text,
        true,
        if entry.is_dir() {
            p.text_muted
        } else if selected {
            p.on_secondary_container
        } else {
            p.text_secondary
        },
    ));

    let row = div().w_full().px(px(8.0)).child(inner);
    if let Some(seq) = hl_seq {
        animate_row_highlight(
            row,
            SharedString::from(format!("row-hl-{seq}")),
            p.primary_container,
            reduce_motion,
        )
    } else {
        row.into_any_element()
    }
}

fn meta_cell(
    width: f32,
    value: String,
    align_right: bool,
    color: gpui_kit::Rgba,
) -> impl IntoElement {
    let mut el = div()
        .w(px(width))
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .text_size(px(12.0))
        .text_color(color);
    if align_right {
        el = el.justify_end();
    }
    el.child(div().truncate().child(value))
}

#[allow(clippy::too_many_arguments)]
fn meta_cell_tooltip(
    idx: usize,
    width: f32,
    value: String,
    tooltip: Option<String>,
    align_right: bool,
    color: gpui_kit::Rgba,
    p: Palette,
) -> impl IntoElement {
    let mut el = div()
        .id(SharedString::from(format!("row-mod-{idx}")))
        .w(px(width))
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .text_size(px(12.0))
        .text_color(color);
    if align_right {
        el = el.justify_end();
    }
    if let Some(tip) = tooltip {
        el = el.tooltip(move |w, cx| m3_tooltip_owned(p, tip.clone()).build(w, cx));
    }
    el.child(div().truncate().child(value))
}

fn render_empty(
    p: Palette,
    glyph: IconName,
    title: &'static str,
    body: &'static str,
    pulse: bool,
    reduce_motion: bool,
) -> impl IntoElement {
    let badge = div()
        .w(px(48.0))
        .h(px(48.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(16.0))
        .bg(p.secondary_container)
        .child(if pulse {
            animate_spin_icon(
                glyph,
                22.0,
                p.on_secondary_container,
                "file-list-spin",
                reduce_motion,
            )
        } else {
            icon(glyph, 22.0, p.on_secondary_container).into_any_element()
        });
    let badge_el = badge.into_any_element();

    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(badge_el)
        .child(
            div()
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(body),
        )
}
