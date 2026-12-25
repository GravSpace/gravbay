//! Material You dialog for automatic version updates (download, SHA-256 verify, install).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::update_modal_hero::render_version_hero;
use crate::components::update_modal_notes::render_release_notes;
use crate::components::update_modal_sections::{
    render_download_progress, render_error_banner, render_ready_banner,
};
use crate::components::UiCallback;
use crate::icons::icon;
use crate::motion::animate_spin_icon;
use crate::theme::Palette;
use crate::updater::UpdateDraft;

/// Actions emitted by the update dialog.
pub struct UpdateModalCallbacks {
    pub on_download: UiCallback,
    pub on_open_installer: UiCallback,
    pub on_open_release_page: UiCallback,
    pub on_skip: UiCallback,
    pub on_close: UiCallback,
}

/// Render the Material You auto-update dialog with version delta, notes, and download state.
pub fn render_update_modal(
    p: Palette,
    draft: &UpdateDraft,
    speed_bps: u64,
    reduce_motion: bool,
    cb: UpdateModalCallbacks,
) -> impl IntoElement {
    let info = &draft.info;
    let on_web = Rc::new(cb.on_open_release_page);
    let on_close = Rc::new(cb.on_close);
    let on_web_notes = on_web.clone();

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(render_version_hero(p, info))
        .child(render_release_notes(
            p,
            &info.notes,
            Box::new(move |w, cx| on_web_notes(w, cx)),
        ));

    if draft.downloading {
        body = body.child(render_download_progress(p, draft, speed_bps, reduce_motion));
    } else if let Some(path) = &draft.ready_path {
        body = body.child(render_ready_banner(p, path, draft.verified_sha256));
    } else if let Some(err) = &draft.error {
        body = body.child(render_error_banner(p, err));
    }

    let primary_btn = build_primary_action(
        p,
        draft,
        reduce_motion,
        cb.on_download,
        cb.on_open_installer,
        on_web,
    );
    let show_skip = !draft.downloading && draft.ready_path.is_none();
    let secondary_label = if draft.downloading {
        "Hide"
    } else if draft.ready_path.is_some() {
        "Close"
    } else {
        "Later"
    };
    let on_close_header = on_close.clone();
    let on_close_footer = on_close;

    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(if show_skip {
            div()
                .id("upd-skip")
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(999.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                .cursor_pointer()
                .on_click(move |_, w, cx| (cb.on_skip)(w, cx))
                .child("Skip this version")
                .into_any_element()
        } else {
            div().into_any_element()
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dialog_btn(
                    p,
                    "upd-later",
                    secondary_label,
                    false,
                    false,
                    Box::new(move |w, cx| on_close_footer(w, cx)),
                ))
                .child(primary_btn),
        );

    modal_shell(
        p,
        ModalHeader {
            title: "Update available",
            subtitle: Some(SharedString::from(info.title.clone())),
            glyph: Some(IconName::ArrowUp),
            icon_color: Some(p.primary),
            width: 520.0,
            reduce_motion,
            anim_id: "update",
        },
        Some(Box::new(move |w, cx| on_close_header(w, cx))),
        body,
        footer,
    )
}

fn build_primary_action(
    p: Palette,
    draft: &UpdateDraft,
    reduce_motion: bool,
    on_download: UiCallback,
    on_open_installer: UiCallback,
    on_open_release_page: Rc<UiCallback>,
) -> gpui_kit::AnyElement {
    if draft.ready_path.is_some() {
        return dialog_btn(
            p,
            "upd-open",
            "Open installer",
            true,
            false,
            on_open_installer,
        )
        .into_any_element();
    }
    if draft.downloading {
        return div()
            .h(px(34.0))
            .px(px(16.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(999.0))
            .bg(p.bg_pill_idle)
            .border_1()
            .border_color(p.border_subtle)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_secondary)
            .child(animate_spin_icon(
                IconName::LoaderCircle,
                13.0,
                p.text_secondary,
                "upd-btn-spin",
                reduce_motion,
            ))
            .child("Downloading…")
            .into_any_element();
    }
    if draft.info.asset.is_some() {
        let (label, glyph) = if draft.error.is_some() {
            ("Retry download", IconName::RefreshCw)
        } else {
            ("Download update", IconName::Download)
        };
        return div()
            .id("upd-download")
            .h(px(34.0))
            .px(px(18.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(999.0))
            .bg(p.primary)
            .border_1()
            .border_color(p.primary)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.on_primary)
            .hover(|s| s.opacity(0.92))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_download(w, cx))
            .child(icon(glyph, 13.5, p.on_primary))
            .child(label)
            .into_any_element();
    }
    dialog_btn(
        p,
        "upd-web",
        "Open release page",
        true,
        false,
        Box::new(move |w, cx| on_open_release_page(w, cx)),
    )
    .into_any_element()
}
