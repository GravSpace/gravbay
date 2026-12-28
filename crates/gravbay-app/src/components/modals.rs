//! TOFU host key confirmation, destructive delete, text prompt, chmod, and command palette modals.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::components::modal_ui::{
    dialog_btn, field_row, modal_shell, password_field_row, ModalHeader,
};
use crate::components::UiCallback;
use crate::icons::icon;
use crate::state::HostKeyPrompt;
use crate::theme::Palette;

/// Render the explicit SHA-256 host key confirmation dialog.
pub fn render_host_key_modal(
    p: Palette,
    prompt: &HostKeyPrompt,
    reduce_motion: bool,
    on_cancel: UiCallback,
    on_trust: UiCallback,
) -> impl IntoElement {
    let mismatch = prompt.expected.is_some();
    let title = if mismatch {
        "Host key changed"
    } else {
        "Trust new host key"
    };
    let mut body = div().flex().flex_col().gap(px(10.0)).child(
        div()
            .text_size(px(12.5))
            .text_color(p.text_secondary)
            .child(if mismatch {
                format!(
                    "The SSH fingerprint for {}:{} differs from your saved record. Do not continue unless you expected this change.",
                    prompt.host, prompt.port
                )
            } else {
                format!(
                    "Verify the SHA-256 fingerprint for {}:{} before saving it to known_hosts.",
                    prompt.host, prompt.port
                )
            }),
    );

    if let Some(expected) = &prompt.expected {
        body = body.child(fingerprint_box(
            p,
            "Previous fingerprint",
            expected,
            p.status_error,
        ));
    }
    body = body.child(fingerprint_box(
        p,
        "Observed fingerprint",
        &prompt.actual,
        if mismatch {
            p.status_error
        } else {
            p.border_pill_active
        },
    ));

    modal_shell(
        p,
        ModalHeader {
            title,
            subtitle: Some(SharedString::from(format!(
                "{}:{}",
                prompt.host, prompt.port
            ))),
            glyph: Some(if mismatch {
                IconName::ShieldAlert
            } else {
                IconName::Shield
            }),
            icon_color: Some(if mismatch {
                p.status_error
            } else {
                p.status_warning
            }),
            width: 480.0,
            reduce_motion,
            anim_id: "host-key",
        },
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "hk-cancel",
                "Cancel",
                !mismatch,
                false,
                on_cancel,
            ))
            .child(dialog_btn(
                p,
                "hk-trust",
                if mismatch {
                    "Replace & connect"
                } else {
                    "Trust & connect"
                },
                false,
                mismatch,
                on_trust,
            )),
    )
}

fn fingerprint_box(
    p: Palette,
    label: &'static str,
    value: &str,
    border_color: gpui_kit::Rgba,
) -> impl IntoElement {
    div()
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .rounded(px(8.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(border_color)
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_primary)
                .child(value.to_string()),
        )
}

/// Destructive delete confirmation (`DESIGN.md` §7: error button, never default).
pub fn render_delete_modal(
    p: Palette,
    name: &str,
    is_dir: bool,
    reduce_motion: bool,
    on_cancel: UiCallback,
    on_confirm: UiCallback,
) -> impl IntoElement {
    let body = if is_dir {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(p.text_primary)
                    .child(format!(
                        "Delete folder \"{name}\" and ALL files and subfolders inside it?"
                    )),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.status_error)
                    .child("This recursive deletion cannot be undone."),
            )
            .into_any_element()
    } else {
        div()
            .text_size(px(13.0))
            .text_color(p.text_secondary)
            .child(format!(
                "Delete \"{name}\" from the remote server? This action cannot be undone."
            ))
            .into_any_element()
    };
    modal_shell(
        p,
        ModalHeader {
            title: if is_dir {
                "Delete folder and contents"
            } else {
                "Confirm delete"
            },
            subtitle: Some(SharedString::from(name.to_string())),
            glyph: Some(IconName::Trash),
            icon_color: Some(p.status_error),
            width: 440.0,
            reduce_motion,
            anim_id: "delete",
        },
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "del-cancel",
                "Cancel",
                true,
                false,
                on_cancel,
            ))
            .child(dialog_btn(
                p,
                "del-confirm",
                if is_dir { "Delete folder" } else { "Delete" },
                false,
                true,
                on_confirm,
            )),
    )
}

/// Text configuration for [`render_prompt_modal`].
pub struct PromptModalProps {
    pub title: &'static str,
    pub subtitle: Option<SharedString>,
    pub field_label: &'static str,
    pub confirm_label: &'static str,
    pub extra_hint: Option<SharedString>,
    pub masked: bool,
    pub reduce_motion: bool,
}

/// Single-line text prompt modal (New folder, Rename, Filter, or masked passphrase prompt).
pub fn render_prompt_modal(
    p: Palette,
    props: PromptModalProps,
    input: &Entity<InputState>,
    on_cancel: UiCallback,
    on_confirm: UiCallback,
) -> impl IntoElement {
    let field = if props.masked {
        password_field_row(p, props.field_label, input).into_any_element()
    } else {
        field_row(p, props.field_label, input).into_any_element()
    };
    let mut body = div().flex().flex_col().gap(px(8.0)).child(field);
    if let Some(hint) = props.extra_hint {
        body = body.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child(hint),
        );
    }

    modal_shell(
        p,
        ModalHeader {
            title: props.title,
            subtitle: props.subtitle,
            glyph: None,
            icon_color: None,
            width: 400.0,
            reduce_motion: props.reduce_motion,
            anim_id: "prompt",
        },
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "pr-cancel",
                "Cancel",
                false,
                false,
                on_cancel,
            ))
            .child(dialog_btn(
                p,
                "pr-confirm",
                props.confirm_label,
                true,
                false,
                on_confirm,
            )),
    )
}

/// Action entry inside the command palette.
pub struct PaletteAction {
    pub id: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
}

/// Render the fuzzy command palette (`Ctrl/⌘ + Shift + P` or `⌘K`) with recent folders (`N1`).
#[allow(clippy::too_many_arguments)]
pub fn render_command_palette(
    p: Palette,
    input: &Entity<InputState>,
    query: &str,
    actions: &[PaletteAction],
    recent_paths: &[(String, String)],
    reduce_motion: bool,
    on_run: impl Fn(&'static str, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_recent: impl Fn((String, String), &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_close: UiCallback,
) -> impl IntoElement {
    let q = query.trim().to_lowercase();
    let cb = std::rc::Rc::new(on_run);
    let cb_rec = std::rc::Rc::new(on_recent);
    let mut list = div()
        .id("palette-action-list")
        .max_h(px(340.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(2.0));
    let mut count = 0usize;
    let matching_recent: Vec<&(String, String)> = recent_paths
        .iter()
        .filter(|(bm, path)| {
            q.is_empty()
                || bm.to_lowercase().contains(&q)
                || path.to_lowercase().contains(&q)
        })
        .take(6)
        .collect();
    if !matching_recent.is_empty() {
        list = list.child(
            div()
                .px(px(10.0))
                .pt(px(4.0))
                .pb(px(2.0))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_muted)
                .child("Recent folders"),
        );
        for (idx, (bm, path)) in matching_recent.into_iter().enumerate() {
            count += 1;
            let bm_c = bm.clone();
            let path_c = path.clone();
            let rc = cb_rec.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("pal-rec-{idx}")))
                    .h(px(30.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .rounded(px(8.0))
                    .hover(move |s| s.bg(p.bg_hover))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| rc((bm_c.clone(), path_c.clone()), w, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .min_w(px(0.0))
                            .child(icon(IconName::Folder, 13.0, p.text_muted))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.text_primary)
                                    .truncate()
                                    .child(path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.text_muted)
                            .child(bm.clone()),
                    ),
            );
        }
    }
    for action in actions
        .iter()
        .filter(|a| q.is_empty() || a.label.to_lowercase().contains(&q))
    {
        count += 1;
        let id = action.id;
        let run_c = cb.clone();
        let mut row = div()
            .id(SharedString::from(format!("pal-{id}")))
            .h(px(34.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .rounded(px(8.0))
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| run_c(id, w, cx))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(p.text_primary)
                    .child(action.label),
            );
        if !action.shortcut.is_empty() {
            row = row.child(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(p.bg_input)
                    .border_1()
                    .border_color(p.border_subtle)
                    .text_size(px(11.0))
                    .text_color(p.text_secondary)
                    .child(action.shortcut),
            );
        }
        list = list.child(row);
    }
    if count == 0 {
        list = list.child(
            div()
                .py(px(20.0))
                .flex()
                .justify_center()
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child("No matching commands"),
        );
    }

    let search_bar = div()
        .h(px(38.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(9.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border)
        .child(icon(IconName::Search, 14.0, p.text_muted))
        .child(
            div().flex_1().min_w(px(0.0)).child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            ),
        );

    modal_shell(
        p,
        ModalHeader {
            title: "Command palette",
            subtitle: Some(SharedString::from("Search actions and keyboard shortcuts")),
            glyph: None,
            icon_color: None,
            width: 480.0,
            reduce_motion,
            anim_id: "palette",
        },
        None,
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(search_bar)
            .child(list),
        div().flex().justify_end().child(dialog_btn(
            p,
            "pal-close",
            "Close",
            false,
            false,
            on_close,
        )),
    )
}
