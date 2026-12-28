//! Material You Batch Rename modal with live before → after preview (`F11`).

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::app_batch_rename::{compute_batch_renames, BatchRenameDraft, BatchRenameInputs};
use crate::components::modal_ui::{checkbox_card, dialog_btn, field_row, modal_shell, ModalHeader};
use crate::components::UiCallback;
use crate::theme::Palette;

/// Callbacks emitted by the Batch Rename dialog.
pub struct BatchRenameCallbacks {
    pub on_toggle_numbered: UiCallback,
    pub on_refresh_preview: UiCallback,
    pub on_apply: UiCallback,
    pub on_cancel: UiCallback,
}

/// Render the Batch Rename dialog with live preview list.
pub fn render_batch_rename_modal(
    p: Palette,
    draft: &BatchRenameDraft,
    inputs: &BatchRenameInputs,
    reduce_motion: bool,
    cb: BatchRenameCallbacks,
) -> impl IntoElement {
    let pairs = compute_batch_renames(&draft.original_names, &draft.opts);
    let changed_count = pairs
        .iter()
        .filter(|(old, new)| old != new && !new.trim().is_empty())
        .count();

    let mut preview = div()
        .id("br-preview-scroll")
        .max_h(px(180.0))
        .overflow_y_scroll()
        .p(px(10.0))
        .rounded(px(12.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_col()
        .gap(px(4.0));
    for (old, new) in pairs.iter().take(40) {
        let changed = old != new;
        preview = preview.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(11.5))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(p.text_muted)
                        .child(old.clone()),
                )
                .child(div().text_color(p.text_muted).child("→"))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(if changed {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if changed { p.accent } else { p.text_secondary })
                        .child(new.clone()),
                ),
        );
    }

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(div().flex_1().child(field_row(p, "Prefix", &inputs.prefix)))
                .child(div().flex_1().child(field_row(p, "Suffix", &inputs.suffix))),
        )
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(div().flex_1().child(field_row(p, "Find", &inputs.find)))
                .child(div().flex_1().child(field_row(p, "Replace", &inputs.replace))),
        )
        .child(checkbox_card(
            p,
            "br-numbered",
            "Prefix sequential numbers (001_, 002_, …)",
            draft.opts.numbered,
            cb.on_toggle_numbered,
        ))
        .child(preview);

    let header = ModalHeader {
        title: "Batch rename",
        subtitle: Some(SharedString::from(format!(
            "{} files in {} · {} changed",
            draft.original_names.len(),
            draft.dir.as_str(),
            changed_count
        ))),
        glyph: Some(IconName::SquarePen),
        icon_color: Some(p.accent),
        width: 540.0,
        reduce_motion,
        anim_id: "batch-rename",
    };

    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(dialog_btn(
            p,
            "br-preview",
            "Update preview",
            false,
            draft.running,
            cb.on_refresh_preview,
        ))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(dialog_btn(
                    p,
                    "br-cancel",
                    "Cancel",
                    false,
                    draft.running,
                    cb.on_cancel,
                ))
                .child(dialog_btn(
                    p,
                    "br-apply",
                    if draft.running { "Renaming…" } else { "Apply rename" },
                    true,
                    draft.running || changed_count == 0,
                    cb.on_apply,
                )),
        );

    modal_shell(p, header, None, body, footer)
}
