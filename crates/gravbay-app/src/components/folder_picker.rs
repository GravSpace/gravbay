//! Inline remote subfolder browser and prefix search panel inside `Copy to…`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::RemotePath;

use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::motion::animate_spin_icon;
use crate::state::clipboard::FolderPickerState;
use crate::theme::Palette;

/// Callbacks emitted by the inline destination folder picker and search bar.
pub struct FolderPickerCallbacks {
    pub on_nav: ArgCallback<RemotePath>,
    pub on_search: ArgCallback<bool>,
    pub on_clear_search: UiCallback,
    pub on_use_result: ArgCallback<RemotePath>,
    pub on_add_result: ArgCallback<RemotePath>,
    pub on_apply: UiCallback,
    pub on_close: UiCallback,
}

/// Render the inline subfolder browser + recursive/prefix search box.
pub fn render_picker_box(
    p: Palette,
    target_label: &str,
    picker: &FolderPickerState,
    search_input: Option<&Entity<InputState>>,
    reduce_motion: bool,
    cb: FolderPickerCallbacks,
) -> impl IntoElement {
    let nav = Rc::new(cb.on_nav);
    let search_cb = Rc::new(cb.on_search);
    let use_cb = Rc::new(cb.on_use_result);
    let add_cb = Rc::new(cb.on_add_result);

    let mut header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_primary)
                .truncate()
                .child(format!("{target_label}: {}", picker.dir)),
        );
    if let Some(parent) = picker.dir.parent() {
        let nav_up = nav.clone();
        header = header.child(
            div()
                .id("pk-up")
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(6.0))
                .bg(p.bg_pill_idle)
                .text_size(px(10.5))
                .text_color(p.text_secondary)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| nav_up(parent.clone(), w, cx))
                .child("Up"),
        );
    }

    let search_row = build_search_row(
        p,
        picker,
        search_input,
        reduce_motion,
        search_cb,
        cb.on_clear_search,
    );
    let list_body = build_results_list(p, picker, reduce_motion, nav, use_cb, add_cb);

    div()
        .p(px(9.0))
        .flex()
        .flex_col()
        .gap(px(7.0))
        .rounded(px(10.0))
        .bg(p.bg_pane)
        .border_1()
        .border_color(p.border_subtle)
        .child(header)
        .child(search_row)
        .child(list_body)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.text_muted)
                        .child("Enter to search, or type /path to jump"),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("pk-close")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(999.0))
                                .text_size(px(11.0))
                                .text_color(p.text_secondary)
                                .hover(move |s| s.bg(p.bg_hover))
                                .cursor_pointer()
                                .on_click(move |_, w, cx| (cb.on_close)(w, cx))
                                .child("Close"),
                        )
                        .child(
                            div()
                                .id("pk-use")
                                .px(px(10.0))
                                .py(px(3.0))
                                .rounded(px(999.0))
                                .bg(p.primary)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.on_primary)
                                .cursor_pointer()
                                .on_click(move |_, w, cx| (cb.on_apply)(w, cx))
                                .child("Use this folder"),
                        ),
                ),
        )
}

fn build_search_row(
    p: Palette,
    picker: &FolderPickerState,
    search_input: Option<&Entity<InputState>>,
    reduce_motion: bool,
    on_search: Rc<ArgCallback<bool>>,
    on_clear: UiCallback,
) -> impl IntoElement {
    let busy = picker.searching;
    let on_cur = on_search.clone();
    let on_all = on_search;
    let mut row = div().flex().items_center().gap(px(6.0));
    let mut box_el = div()
        .flex_1()
        .min_w(px(0.0))
        .h(px(28.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(8.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(if picker.search_active {
            p.primary
        } else {
            p.border
        })
        .child(if busy {
            animate_spin_icon(
                IconName::LoaderCircle,
                12.5,
                p.primary,
                "pk-spin",
                reduce_motion,
            )
        } else {
            icon(IconName::Search, 12.5, p.text_muted).into_any_element()
        });
    if let Some(input) = search_input {
        box_el = box_el.child(
            div().flex_1().min_w(px(0.0)).h_full().child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .h_full(),
            ),
        );
    }
    if picker.search_active || !picker.search_query.trim().is_empty() {
        box_el = box_el.child(
            div()
                .id("pk-clear-q")
                .w(px(18.0))
                .h(px(18.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_clear(w, cx))
                .child(icon(IconName::X, 11.0, p.text_muted)),
        );
    }
    row = row.child(box_el);
    row = row
        .child(
            div()
                .id("pk-search-btn")
                .h(px(28.0))
                .px(px(9.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .rounded(px(8.0))
                .bg(p.secondary_container)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.on_secondary_container)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_cur(false, w, cx))
                .child("Search"),
        )
        .child(
            div()
                .id("pk-search-root")
                .h(px(28.0))
                .px(px(8.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .rounded(px(8.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.0))
                .text_color(p.text_secondary)
                .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_all(true, w, cx))
                .child("All /"),
        );
    row
}

fn build_results_list(
    p: Palette,
    picker: &FolderPickerState,
    reduce_motion: bool,
    nav: Rc<ArgCallback<RemotePath>>,
    use_cb: Rc<ArgCallback<RemotePath>>,
    add_cb: Rc<ArgCallback<RemotePath>>,
) -> impl IntoElement {
    let mut folders = div()
        .id("pk-folders")
        .max_h(px(138.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(2.0));

    if let Some(err) = &picker.error {
        return folders.child(
            div()
                .py(px(6.0))
                .px(px(4.0))
                .text_size(px(11.0))
                .text_color(p.status_error)
                .child(err.clone()),
        );
    }

    if picker.searching {
        return folders.child(
            div()
                .py(px(8.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(animate_spin_icon(
                    IconName::LoaderCircle,
                    12.0,
                    p.primary,
                    "pk-searching",
                    reduce_motion,
                ))
                .child("Searching folders…"),
        );
    }

    if picker.search_active {
        if picker.search_results.is_empty() {
            return folders.child(
                div()
                    .py(px(6.0))
                    .text_size(px(11.0))
                    .text_color(p.text_muted)
                    .child("No matching folders found"),
            );
        }
        for (idx, path) in picker.search_results.iter().enumerate() {
            let use_p = path.clone();
            let add_p = path.clone();
            let use_fn = use_cb.clone();
            let add_fn = add_cb.clone();
            folders = folders.child(
                div()
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("pk-res-{idx}")))
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .px(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .rounded(px(6.0))
                            .hover(move |s| s.bg(p.bg_hover))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| use_fn(use_p.clone(), w, cx))
                            .child(icon(IconName::Folder, 12.5, p.folder_amber))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(11.5))
                                    .text_color(p.text_primary)
                                    .truncate()
                                    .child(path.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("pk-add-res-{idx}")))
                            .w(px(22.0))
                            .h(px(22.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .bg(p.bg_pill_idle)
                            .hover(move |s| s.bg(p.secondary_container))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| add_fn(add_p.clone(), w, cx))
                            .child(icon(IconName::Plus, 11.0, p.primary)),
                    ),
            );
        }
        return folders;
    }

    if picker.loading {
        return folders.child(
            div()
                .py(px(8.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(animate_spin_icon(
                    IconName::LoaderCircle,
                    12.0,
                    p.primary,
                    "pk-loading",
                    reduce_motion,
                ))
                .child("Loading folders…"),
        );
    }

    let filtered = picker.filtered_subfolders();
    if filtered.is_empty() {
        let msg = if picker.search_query.trim().is_empty() {
            "No subfolders here"
        } else {
            "No match in this folder — press Search or All /"
        };
        return folders.child(
            div()
                .py(px(6.0))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(msg),
        );
    }

    for (idx, sub) in filtered.into_iter().enumerate() {
        let path = sub.path.clone();
        let nav_sub = nav.clone();
        folders = folders.child(
            div()
                .id(SharedString::from(format!("pk-sub-{idx}")))
                .h(px(24.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(6.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| nav_sub(path.clone(), w, cx))
                .child(icon(IconName::Folder, 12.5, p.folder_amber))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_primary)
                        .truncate()
                        .child(sub.name.clone()),
                ),
        );
    }
    folders
}
