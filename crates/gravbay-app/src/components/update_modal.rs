//! Material You dialog for automatic version updates (download, SHA-256 verify, install).

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, relative, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;

use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::UiCallback;
use crate::icons::icon;
use crate::motion::{animate_pulse, animate_spin_icon};
use crate::theme::Palette;
use crate::updater::{UpdateDraft, CURRENT_VERSION};

/// Actions emitted by the update dialog.
pub struct UpdateModalCallbacks {
    pub on_download: UiCallback,
    pub on_open_installer: UiCallback,
    pub on_open_release_page: UiCallback,
    pub on_skip: UiCallback,
    pub on_close: UiCallback,
}

/// Render the auto-update dialog showing version delta, notes, and download progress.
pub fn render_update_modal(
    p: Palette,
    draft: &UpdateDraft,
    reduce_motion: bool,
    cb: UpdateModalCallbacks,
) -> impl IntoElement {
    let info = &draft.info;
    let notes_preview = if info.notes.is_empty() {
        "A newer release is available on GitHub Releases.".to_string()
    } else {
        info.notes.chars().take(600).collect()
    };

    let version_row = div()
        .p(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(12.0))
        .bg(p.secondary_container)
        .border_1()
        .border_color(p.border_pill_active)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_secondary)
                        .child(format!("v{CURRENT_VERSION}")),
                )
                .child(icon(IconName::ArrowRight, 13.0, p.text_muted))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.on_secondary_container)
                        .child(format!("v{}", info.version)),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_secondary)
                .child(
                    info.asset
                        .as_ref()
                        .map(|a| format!("{} · {}", a.name, format_bytes(a.size)))
                        .unwrap_or_else(|| "Release page".to_string()),
                ),
        );

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(version_row)
        .child(
            div()
                .id("upd-notes")
                .max_h(px(150.0))
                .p(px(10.0))
                .overflow_y_scroll()
                .rounded(px(10.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child(notes_preview),
        );

    if draft.downloading {
        let pct = draft.progress();
        let fill = div()
            .h_full()
            .w(relative(if draft.total_bytes > 0 { pct } else { 0.4 }))
            .rounded(px(3.0))
            .bg(p.primary);
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.5))
                        .text_color(p.text_secondary)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(animate_spin_icon(
                                    IconName::LoaderCircle,
                                    12.0,
                                    p.primary,
                                    "upd-dl-spin",
                                    reduce_motion,
                                ))
                                .child("Downloading update…"),
                        )
                        .child(format!(
                            "{} / {}",
                            format_bytes(draft.downloaded_bytes),
                            format_bytes(draft.total_bytes)
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.0))
                        .rounded(px(3.0))
                        .bg(p.bg_hover)
                        .overflow_hidden()
                        .child(if draft.total_bytes == 0 {
                            animate_pulse(fill, "upd-bar-pulse", reduce_motion)
                        } else {
                            fill.into_any_element()
                        }),
                ),
        );
    } else if let Some(path) = &draft.ready_path {
        let msg = if draft.verified_sha256 {
            format!("Ready & SHA-256 verified: {}", path.display())
        } else {
            format!("Downloaded (no checksum published): {}", path.display())
        };
        body = body.child(
            div()
                .p(px(8.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(8.0))
                .bg(p.secondary_container)
                .text_size(px(11.5))
                .text_color(p.status_success)
                .child(icon(IconName::CircleCheck, 13.0, p.status_success))
                .child(div().flex_1().min_w(px(0.0)).truncate().child(msg)),
        );
    } else if let Some(err) = &draft.error {
        body = body.child(
            div()
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(p.error_container)
                .text_size(px(11.5))
                .text_color(p.status_error)
                .child(err.clone()),
        );
    }

    let primary_btn = if draft.ready_path.is_some() {
        dialog_btn(
            p,
            "upd-open",
            "Open installer",
            true,
            false,
            cb.on_open_installer,
        )
        .into_any_element()
    } else if draft.downloading {
        div()
            .h(px(32.0))
            .px(px(14.0))
            .flex()
            .items_center()
            .rounded(px(999.0))
            .bg(p.bg_pill_idle)
            .text_size(px(12.0))
            .text_color(p.text_muted)
            .child("Downloading…")
            .into_any_element()
    } else if info.asset.is_some() {
        dialog_btn(
            p,
            "upd-download",
            "Download update",
            true,
            false,
            cb.on_download,
        )
        .into_any_element()
    } else {
        dialog_btn(
            p,
            "upd-web",
            "Open release page",
            true,
            false,
            cb.on_open_release_page,
        )
        .into_any_element()
    };

    modal_shell(
        p,
        ModalHeader {
            title: "Update available",
            subtitle: Some(SharedString::from(info.title.clone())),
            glyph: Some(IconName::ArrowUp),
            icon_color: Some(p.primary),
            width: 490.0,
            reduce_motion,
            anim_id: "update",
        },
        None,
        body,
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .id("upd-skip")
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(999.0))
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| (cb.on_skip)(w, cx))
                    .child("Skip this version"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(dialog_btn(
                        p,
                        "upd-later",
                        "Later",
                        false,
                        false,
                        cb.on_close,
                    ))
                    .child(primary_btn),
            ),
    )
}
