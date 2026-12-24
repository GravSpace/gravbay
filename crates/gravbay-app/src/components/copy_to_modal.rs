//! Material You modal for copying a file or folder to multiple editable destination paths.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::RemotePath;

use crate::components::folder_picker::{render_picker_box, FolderPickerCallbacks};
use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::state::clipboard::CopyToDraft;
use crate::theme::Palette;

/// Callbacks emitted by the multi-destination `Copy to…` modal.
pub struct CopyToCallbacks {
    pub on_toggle_target: ArgCallback<u64>,
    pub on_toggle_all: ArgCallback<bool>,
    pub on_add_path_for_tab: ArgCallback<u64>,
    pub on_remove_target: ArgCallback<u64>,
    pub on_open_picker: ArgCallback<u64>,
    pub on_picker_nav: ArgCallback<RemotePath>,
    pub on_picker_search: ArgCallback<bool>,
    pub on_picker_clear_search: UiCallback,
    pub on_picker_use_result: ArgCallback<RemotePath>,
    pub on_picker_add_result: ArgCallback<RemotePath>,
    pub on_picker_apply: UiCallback,
    pub on_picker_close: UiCallback,
    pub on_toggle_overwrite: UiCallback,
    pub on_cancel: UiCallback,
    pub on_confirm: UiCallback,
}

/// Render the multi-destination copy dialog with editable paths, `+ Add path`, and folder picker.
pub fn render_copy_to_modal(
    p: Palette,
    draft: &CopyToDraft,
    inputs: &HashMap<u64, Entity<InputState>>,
    picker_search_input: Option<&Entity<InputState>>,
    reduce_motion: bool,
    cb: CopyToCallbacks,
) -> impl IntoElement {
    let selected_count = draft.selected_count();
    let all_selected = !draft.targets.is_empty() && selected_count == draft.targets.len();
    let can_remove = draft.targets.len() > 1;
    let cb_toggle = Rc::new(cb.on_toggle_target);
    let cb_remove = Rc::new(cb.on_remove_target);
    let cb_browse = Rc::new(cb.on_open_picker);
    let cb_add = Rc::new(cb.on_add_path_for_tab);

    let mut list = div()
        .id("copy-to-list")
        .flex()
        .flex_col()
        .gap(px(8.0))
        .max_h(px(280.0))
        .overflow_y_scroll();

    for target in &draft.targets {
        let tid = target.id;
        let is_checked = target.selected;
        let picking_this = draft.picker.as_ref().is_some_and(|pk| pk.target_id == tid);
        let cb_t = cb_toggle.clone();
        let cb_b = cb_browse.clone();
        let cb_r = cb_remove.clone();

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .id(SharedString::from(format!("ct-chk-{tid}")))
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| cb_t(tid, w, cx))
                    .child(checkbox_chip(p, is_checked))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if is_checked {
                                p.on_secondary_container
                            } else {
                                p.text_primary
                            })
                            .truncate()
                            .child(target.label.clone()),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(999.0))
                            .bg(p.bg_hover)
                            .text_size(px(10.0))
                            .text_color(p.text_secondary)
                            .child(target.protocol_name),
                    ),
            );
        if can_remove {
            header = header.child(
                div()
                    .id(SharedString::from(format!("ct-del-{tid}")))
                    .w(px(22.0))
                    .h(px(22.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .hover(move |s| s.bg(p.error_container))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| cb_r(tid, w, cx))
                    .child(icon(IconName::X, 12.0, p.text_muted)),
            );
        }

        let mut path_row = div().flex().items_center().gap(px(6.0));
        if let Some(input) = inputs.get(&tid) {
            path_row = path_row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h(px(30.0))
                    .px(px(2.0))
                    .flex()
                    .items_center()
                    .rounded(px(9.0))
                    .bg(p.bg_pane)
                    .border_1()
                    .border_color(if picking_this { p.primary } else { p.border })
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .h_full(),
                    ),
            );
        } else {
            path_row = path_row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(11.5))
                    .text_color(p.text_secondary)
                    .truncate()
                    .child(target.path_text.clone()),
            );
        }
        path_row = path_row.child(
            div()
                .id(SharedString::from(format!("ct-browse-{tid}")))
                .h(px(30.0))
                .px(px(10.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded(px(9.0))
                .bg(if picking_this {
                    p.primary_container
                } else {
                    p.bg_pill_idle
                })
                .border_1()
                .border_color(if picking_this {
                    p.primary
                } else {
                    p.border_subtle
                })
                .hover(move |s| if picking_this { s } else { s.bg(p.bg_hover) })
                .cursor_pointer()
                .on_click(move |_, w, cx| cb_b(tid, w, cx))
                .child(icon(
                    IconName::FolderOpen,
                    12.5,
                    if picking_this {
                        p.on_primary_container
                    } else {
                        p.text_secondary
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if picking_this {
                            p.on_primary_container
                        } else {
                            p.text_primary
                        })
                        .child("Browse"),
                ),
        );

        let card = div()
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .rounded(px(12.0))
            .bg(if is_checked {
                p.secondary_container
            } else {
                p.bg_input
            })
            .border_1()
            .border_color(if is_checked {
                p.border_pill_active
            } else {
                p.border_subtle
            })
            .child(header)
            .child(path_row);

        list = list.child(card);
    }

    let picker_el = draft.picker.as_ref().map(|picker| {
        let target_label = draft
            .targets
            .iter()
            .find(|t| t.id == picker.target_id)
            .map(|t| t.label.as_str())
            .unwrap_or("destination");
        render_picker_box(
            p,
            target_label,
            picker,
            picker_search_input,
            reduce_motion,
            FolderPickerCallbacks {
                on_nav: cb.on_picker_nav,
                on_search: cb.on_picker_search,
                on_clear_search: cb.on_picker_clear_search,
                on_use_result: cb.on_picker_use_result,
                on_add_result: cb.on_picker_add_result,
                on_apply: cb.on_picker_apply,
                on_close: cb.on_picker_close,
            },
        )
    });

    build_shell_wrap(
        p,
        draft,
        selected_count,
        all_selected,
        reduce_motion,
        list,
        picker_el,
        cb_add,
        cb.on_toggle_all,
        cb.on_toggle_overwrite,
        cb.on_cancel,
        cb.on_confirm,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_shell_wrap(
    p: Palette,
    draft: &CopyToDraft,
    selected_count: usize,
    all_selected: bool,
    reduce_motion: bool,
    list: impl IntoElement,
    picker_el: Option<impl IntoElement>,
    cb_add: Rc<ArgCallback<u64>>,
    on_toggle_all: ArgCallback<bool>,
    on_toggle_overwrite: UiCallback,
    on_cancel: UiCallback,
    on_confirm: UiCallback,
) -> gpui_kit::AnyElement {
    let mut add_bar = div().flex().items_center().flex_wrap().gap(px(6.0)).child(
        div()
            .text_size(px(11.0))
            .text_color(p.text_muted)
            .child("Add path on:"),
    );
    for opt in &draft.tab_options {
        let tab_id = opt.tab_id;
        let cb_a = cb_add.clone();
        add_bar = add_bar.child(
            div()
                .id(SharedString::from(format!("ct-add-{tab_id}")))
                .h(px(24.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .rounded(px(999.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| cb_a(tab_id, w, cx))
                .child(icon(IconName::Plus, 11.0, p.primary))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child(opt.label.clone()),
                ),
        );
    }

    let select_all_row = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(format!(
                    "Destinations ({selected_count}/{} selected)",
                    draft.targets.len()
                )),
        )
        .child(
            div()
                .id("ct-toggle-all")
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(999.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.primary)
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_toggle_all(!all_selected, w, cx))
                .child(if all_selected {
                    "Clear all"
                } else {
                    "Select all"
                }),
        );

    let overwrite_row = div()
        .id("ct-overwrite")
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_toggle_overwrite(w, cx))
        .child(checkbox_chip(p, draft.overwrite))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child("Overwrite existing files with the same name"),
        );

    let confirm_label = if selected_count == 1 {
        "Copy to 1 path"
    } else {
        "Copy to selected"
    };

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(select_all_row)
        .child(list);
    if let Some(pk) = picker_el {
        body = body.child(pk);
    }
    body = body.child(add_bar).child(overwrite_row);

    modal_shell(
        p,
        ModalHeader {
            title: "Copy to destinations",
            subtitle: Some(SharedString::from(format!(
                "{} \"{}\" from {}",
                if draft.is_dir { "Folder" } else { "File" },
                draft.entry_name,
                draft.source_label
            ))),
            glyph: Some(IconName::FolderInput),
            icon_color: Some(p.primary),
            width: 560.0,
            reduce_motion,
            anim_id: "copy-to",
        },
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "ct-cancel",
                "Cancel",
                false,
                false,
                on_cancel,
            ))
            .child(dialog_btn(
                p,
                "ct-confirm",
                confirm_label,
                selected_count > 0,
                false,
                on_confirm,
            )),
    )
    .into_any_element()
}

fn checkbox_chip(p: Palette, checked: bool) -> impl IntoElement {
    div()
        .w(px(17.0))
        .h(px(17.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .bg(if checked { p.primary } else { p.bg_pane })
        .border_1()
        .border_color(if checked { p.primary } else { p.border })
        .child(if checked {
            icon(IconName::Check, 11.5, p.on_primary).into_any_element()
        } else {
            div().into_any_element()
        })
}
