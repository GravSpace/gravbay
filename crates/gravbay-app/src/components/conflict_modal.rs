//! Filename conflict resolution modal (`DESIGN.md` §7: Overwrite uses error color, never default).

use gpui_kit::assets::IconName;
use gpui_kit::{div, px, FontWeight, IntoElement, ParentElement, SharedString, Styled};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::{ConflictAction, Direction, PendingConflict};

use crate::components::modal_ui::{checkbox_card, dialog_btn, modal_shell, ModalHeader};
use crate::components::{ArgCallback, UiCallback};
use crate::theme::Palette;

/// Render the conflict resolution modal when `ConflictRule::Ask` hits an existing file.
pub fn render_conflict_modal(
    p: Palette,
    conflict: &PendingConflict,
    apply_to_all: bool,
    reduce_motion: bool,
    on_toggle_all: UiCallback,
    on_decide: ArgCallback<ConflictAction>,
) -> impl IntoElement {
    let dir_word = match conflict.direction {
        Direction::Upload => "remote server",
        Direction::Download => "local folder",
    };
    let existing = conflict
        .existing_size
        .map(format_bytes)
        .unwrap_or_else(|| "unknown size".to_string());
    let cb = std::rc::Rc::new(on_decide);
    let pick = |action: ConflictAction| {
        let c = cb.clone();
        Box::new(move |w: &mut gpui_kit::Window, cx: &mut gpui_kit::App| c(action, w, cx))
            as UiCallback
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.text_secondary)
                .child(format!(
                    "\"{}\" already exists on the {dir_word}. Choose how to handle this file.",
                    conflict.file_name
                )),
        )
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(stat_card(
                    p,
                    "Source file",
                    format_bytes(conflict.source_size),
                ))
                .child(stat_card(p, "Existing file", existing)),
        )
        .child(checkbox_card(
            p,
            "conflict-apply-all",
            "Apply to remaining conflicts in this queue",
            apply_to_all,
            on_toggle_all,
        ));

    modal_shell(
        p,
        ModalHeader {
            title: "File already exists",
            subtitle: Some(SharedString::from(conflict.file_name.clone())),
            glyph: Some(IconName::Copy),
            icon_color: Some(p.status_warning),
            width: 460.0,
            reduce_motion,
            anim_id: "conflict",
        },
        None,
        body,
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(dialog_btn(
                p,
                "cf-cancel",
                "Cancel",
                false,
                false,
                pick(ConflictAction::Cancel),
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(dialog_btn(
                        p,
                        "cf-skip",
                        "Skip",
                        false,
                        false,
                        pick(ConflictAction::Skip),
                    ))
                    .child(dialog_btn(
                        p,
                        "cf-rename",
                        "Rename",
                        true,
                        false,
                        pick(ConflictAction::Rename),
                    ))
                    .child(dialog_btn(
                        p,
                        "cf-overwrite",
                        "Overwrite",
                        false,
                        true,
                        pick(ConflictAction::Overwrite),
                    )),
            ),
    )
}

fn stat_card(p: Palette, label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex_1()
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .rounded(px(9.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_primary)
                .child(value),
        )
}
