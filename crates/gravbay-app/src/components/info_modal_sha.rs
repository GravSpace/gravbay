//! SHA-256 checksum & local file comparison card for the Get Info modal.

use gpui_kit::{div, px, FontWeight, IntoElement, ParentElement, Styled};

use crate::components::info_modal::{action_pill, mini_copy_btn, section_card};
use crate::components::UiCallback;
use crate::state::modal::InfoDraft;
use crate::theme::Palette;

pub(super) fn render_sha256_section(
    p: Palette,
    draft: &InfoDraft,
    on_compute: UiCallback,
    on_copy: UiCallback,
    on_compare_local: UiCallback,
    on_text_diff: UiCallback,
) -> impl IntoElement {
    let mut card = section_card(p, "SHA-256 checksum");
    if let Some(hex) = &draft.sha256 {
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.0))
                        .text_color(p.text_primary)
                        .truncate()
                        .child(hex.clone()),
                )
                .child(mini_copy_btn(p, "info-copy-sha256", on_copy)),
        );
        let busy_cmp = draft.local_compare.as_ref().is_some_and(|c| c.computing);
        card = card.child(
            div()
                .pt(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(render_compare_badge(p, draft))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(action_pill(
                            p,
                            "info-text-diff",
                            "Text diff…",
                            false,
                            on_text_diff,
                        ))
                        .child(action_pill(
                            p,
                            "info-compare-local",
                            if busy_cmp {
                                "Comparing…"
                            } else {
                                "Compare local…"
                            },
                            busy_cmp,
                            on_compare_local,
                        )),
                ),
        );
    } else {
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(div().text_size(px(11.5)).text_color(p.text_muted).child(
                if draft.computing_sha256 {
                    "Streaming file…"
                } else {
                    "Computed on demand without buffering to RAM"
                },
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(action_pill(
                        p,
                        "info-text-diff",
                        "Diff…",
                        false,
                        on_text_diff,
                    ))
                    .child(action_pill(
                        p,
                        "info-compare-local",
                        "Compare…",
                        draft.computing_sha256,
                        on_compare_local,
                    ))
                    .child(action_pill(
                        p,
                        "info-compute-sha",
                        if draft.computing_sha256 {
                            "Hashing…"
                        } else {
                            "Compute"
                        },
                        draft.computing_sha256,
                        on_compute,
                    )),
            );
        card = card.child(row);
    }
    if let Some(err) = &draft.sha256_error {
        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(p.status_error)
                .child(err.clone()),
        );
    }
    card
}

fn render_compare_badge(p: Palette, draft: &InfoDraft) -> gpui_kit::AnyElement {
    let Some(cmp) = &draft.local_compare else {
        return div()
            .text_size(px(11.0))
            .text_color(p.text_muted)
            .child("Verify against a local file")
            .into_any_element();
    };
    if cmp.computing {
        return div()
            .text_size(px(11.0))
            .text_color(p.text_muted)
            .child(format!("Hashing {}…", cmp.file_name))
            .into_any_element();
    }
    if let Some(err) = &cmp.error {
        return div()
            .text_size(px(11.0))
            .text_color(p.status_error)
            .truncate()
            .child(err.clone())
            .into_any_element();
    }
    let matched = draft
        .sha256
        .as_deref()
        .zip(cmp.sha256.as_deref())
        .map(|(r, l)| r.eq_ignore_ascii_case(l));
    match matched {
        Some(true) => div()
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(999.0))
            .bg(p.bg_input)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.status_success)
            .truncate()
            .child(format!("Match · {}", cmp.file_name))
            .into_any_element(),
        Some(false) => div()
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(999.0))
            .bg(p.error_container)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.status_error)
            .truncate()
            .child(format!("Mismatch · {}", cmp.file_name))
            .into_any_element(),
        None => div()
            .text_size(px(11.0))
            .text_color(p.text_muted)
            .child(cmp.file_name.clone())
            .into_any_element(),
    }
}
