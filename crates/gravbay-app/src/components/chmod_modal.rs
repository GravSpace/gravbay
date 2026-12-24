//! Material You dialog for editing POSIX permissions (`chmod`) and S3/MinIO object ACLs.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::components::modal_ui::{dialog_btn, field_row, modal_shell, ModalHeader};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::state::chmod::{ChmodDraft, PermissionKind, S3_ACL_OPTIONS};
use crate::theme::Palette;

/// Callbacks emitted by the Edit Permissions / Object ACL dialog.
pub struct ChmodCallbacks {
    pub on_toggle_bit: ArgCallback<u32>,
    pub on_select_acl: ArgCallback<String>,
    pub on_cancel: UiCallback,
    pub on_confirm: UiCallback,
}

/// Render either the POSIX Owner/Group/Others permission matrix or the S3/MinIO ACL selector.
pub fn render_chmod_modal(
    p: Palette,
    draft: &ChmodDraft,
    octal_input: Option<&Entity<InputState>>,
    reduce_motion: bool,
    cb: ChmodCallbacks,
) -> impl IntoElement {
    let is_acl = matches!(draft.kind, PermissionKind::S3Acl { .. });
    let title = if is_acl {
        "Object access (ACL)"
    } else {
        "Edit permissions"
    };
    let valid = draft.is_valid();

    let body = match &draft.kind {
        PermissionKind::Posix { mode, .. } => render_posix_body(
            p,
            *mode,
            draft.symbolic(),
            valid,
            octal_input,
            cb.on_toggle_bit,
        )
        .into_any_element(),
        PermissionKind::S3Acl { acl, loading } => {
            render_acl_body(p, acl, *loading, cb.on_select_acl).into_any_element()
        }
    };

    modal_shell(
        p,
        ModalHeader {
            title,
            subtitle: Some(SharedString::from(draft.name.clone())),
            glyph: Some(IconName::Shield),
            icon_color: Some(p.primary),
            width: 440.0,
            reduce_motion,
            anim_id: "chmod",
        },
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "chmod-cancel",
                "Cancel",
                false,
                false,
                cb.on_cancel,
            ))
            .child(dialog_btn(
                p,
                "chmod-apply",
                "Apply",
                valid,
                false,
                if valid {
                    cb.on_confirm
                } else {
                    Box::new(|_, _| {})
                },
            )),
    )
}

fn render_posix_body(
    p: Palette,
    mode: u32,
    symbolic: Option<String>,
    valid: bool,
    octal_input: Option<&Entity<InputState>>,
    on_toggle_bit: ArgCallback<u32>,
) -> impl IntoElement {
    let cb = Rc::new(on_toggle_bit);
    let scopes: [(&'static str, u32); 3] = [("Owner", 6), ("Group", 3), ("Others", 0)];
    let perms: [(&'static str, u32); 3] = [("Read", 0b100), ("Write", 0b010), ("Execute", 0b001)];

    let mut matrix = div()
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(14.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle);

    for (scope_label, shift) in scopes {
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .w(px(64.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_primary)
                    .child(scope_label),
            );
        let mut chips = div().flex_1().flex().items_center().gap(px(6.0));
        for (perm_label, bit) in perms {
            let mask = bit << shift;
            let checked = (mode & mask) != 0;
            let cb_t = cb.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("perm-{mask}")))
                    .flex_1()
                    .h(px(30.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.0))
                    .rounded(px(999.0))
                    .bg(if checked {
                        p.secondary_container
                    } else {
                        p.bg_pane
                    })
                    .border_1()
                    .border_color(if checked {
                        p.border_pill_active
                    } else {
                        p.border_subtle
                    })
                    .hover(move |s| if checked { s } else { s.bg(p.bg_hover) })
                    .cursor_pointer()
                    .on_click(move |_, w, cx| cb_t(mask, w, cx))
                    .child(
                        div()
                            .w(px(12.0))
                            .h(px(12.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if checked {
                                icon(IconName::Check, 12.0, p.primary).into_any_element()
                            } else {
                                div()
                                    .w(px(8.0))
                                    .h(px(8.0))
                                    .rounded(px(3.0))
                                    .border_1()
                                    .border_color(p.border)
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(if checked {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if checked {
                                p.on_secondary_container
                            } else {
                                p.text_secondary
                            })
                            .child(perm_label),
                    ),
            );
        }
        row = row.child(chips);
        matrix = matrix.child(row);
    }

    let mut body = div().flex().flex_col().gap(px(10.0)).child(matrix);
    if let Some(input) = octal_input {
        body = body.child(field_row(p, "Octal mode", input));
    }
    let hint_text = if valid {
        format!("Symbolic: {}", symbolic.unwrap_or_default())
    } else {
        "Enter 3 or 4 octal digits (e.g. 644 or 0755)".to_string()
    };
    body.child(
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(9.0))
            .bg(if valid { p.bg_input } else { p.error_container })
            .border_1()
            .border_color(if valid {
                p.border_subtle
            } else {
                p.error_container
            })
            .text_size(px(12.0))
            .text_color(if valid {
                p.text_secondary
            } else {
                p.on_error_container
            })
            .child(hint_text),
    )
}

fn render_acl_body(
    p: Palette,
    active_acl: &str,
    loading: bool,
    on_select: ArgCallback<String>,
) -> impl IntoElement {
    let cb = Rc::new(on_select);
    let mut list = div().flex().flex_col().gap(px(6.0));
    for (id, desc) in S3_ACL_OPTIONS {
        let selected = active_acl == *id;
        let val = (*id).to_string();
        let cb_s = cb.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!("acl-{id}")))
                .p(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(12.0))
                .bg(if selected {
                    p.secondary_container
                } else {
                    p.bg_input
                })
                .border_1()
                .border_color(if selected {
                    p.border_pill_active
                } else {
                    p.border_subtle
                })
                .hover(move |s| if selected { s } else { s.bg(p.bg_hover) })
                .cursor_pointer()
                .on_click(move |_, w, cx| cb_s(val.clone(), w, cx))
                .child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(999.0))
                        .border_1()
                        .border_color(if selected { p.primary } else { p.border })
                        .bg(if selected { p.primary } else { p.bg_pane })
                        .child(if selected {
                            icon(IconName::Check, 11.0, p.on_primary).into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.0))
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
                        .child(*desc),
                ),
        );
    }

    let note = if loading {
        "Reading current ACL from server…"
    } else {
        "Note: S3/MinIO uses canned ACLs instead of POSIX chmod. Bucket policies may override per-object ACLs."
    };
    div().flex().flex_col().gap(px(10.0)).child(list).child(
        div()
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(9.0))
            .bg(p.bg_input)
            .border_1()
            .border_color(p.border_subtle)
            .text_size(px(11.5))
            .text_color(p.text_muted)
            .child(note),
    )
}
