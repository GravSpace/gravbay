//! Body renderers for the right-side preview panel (editor, image/GIF, PDF, fallback).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::{
    div, img, px, relative, AnyElement, Entity, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, StatefulInteractiveElement, Styled, StyledImage,
};
use gravbay_core::entry::format_bytes;

use crate::components::UiCallback;
use crate::icons::icon;
use crate::motion::animate_pulse;
use crate::state::preview::{PreviewContent, PreviewState};
use crate::theme::Palette;

/// Callbacks needed by body fallback/page-navigation controls.
pub struct PreviewBodyCallbacks {
    pub on_download: UiCallback,
    pub on_open_external: Rc<UiCallback>,
    pub on_prev_page: UiCallback,
    pub on_next_page: UiCallback,
}

/// Render the main scrollable content area below the preview panel header.
pub fn render_preview_body(
    p: Palette,
    state: &PreviewState,
    editor: Option<&Entity<EditorState>>,
    entry_glyph: IconName,
    reduce_motion: bool,
    cb: PreviewBodyCallbacks,
) -> AnyElement {
    match &state.content {
        PreviewContent::Loading => {
            let spinner = div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(icon(IconName::LoaderCircle, 22.0, p.text_muted))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(p.text_muted)
                        .child("Loading file preview…"),
                );
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .items_center()
                .justify_center()
                .child(animate_pulse(spinner, "pv-loading", reduce_motion))
                .into_any_element()
        }
        PreviewContent::Text { editable, .. } => {
            if let Some(ed) = editor {
                div()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(p.bg_input)
                    .child(
                        Editor::new(ed)
                            .w_full()
                            .h(relative(1.0))
                            .appearance(false)
                            .bordered(false)
                            .readonly(!state.editing || !*editable),
                    )
                    .into_any_element()
            } else {
                let ext = cb.on_open_external.clone();
                fallback_card(
                    p,
                    IconName::FileText,
                    "Editor unavailable",
                    "Re-open preview to initialize the text buffer.".to_string(),
                    cb.on_download,
                    Box::new(move |w, cx| ext(w, cx)),
                )
                .into_any_element()
            }
        }
        PreviewContent::Image {
            temp_path,
            pdf_page,
            ..
        } => render_image_body(p, temp_path.clone(), *pdf_page, cb),
        PreviewContent::Binary { reason } => {
            let ext = cb.on_open_external.clone();
            fallback_card(
                p,
                entry_glyph,
                "Preview not available",
                (*reason).to_string(),
                cb.on_download,
                Box::new(move |w, cx| ext(w, cx)),
            )
            .into_any_element()
        }
        PreviewContent::TooLarge {
            size_bytes,
            limit_bytes,
        } => {
            let ext = cb.on_open_external.clone();
            fallback_card(
                p,
                IconName::Info,
                "File too large for preview",
                format!(
                    "Size is {} (limit {}). Download or open in an external editor.",
                    format_bytes(*size_bytes),
                    format_bytes(*limit_bytes)
                ),
                cb.on_download,
                Box::new(move |w, cx| ext(w, cx)),
            )
            .into_any_element()
        }
        PreviewContent::Error(err) => {
            let ext = cb.on_open_external.clone();
            fallback_card(
                p,
                IconName::ShieldAlert,
                "Could not load preview",
                err.clone(),
                cb.on_download,
                Box::new(move |w, cx| ext(w, cx)),
            )
            .into_any_element()
        }
    }
}

fn render_image_body(
    p: Palette,
    temp_path: std::path::PathBuf,
    pdf_page: Option<usize>,
    cb: PreviewBodyCallbacks,
) -> AnyElement {
    let ext_fallback = cb.on_open_external.clone();
    let img_view = div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .p(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(p.bg_input)
        .child(
            img(temp_path)
                .w_full()
                .h_full()
                .object_fit(ObjectFit::Contain)
                .rounded(px(10.0))
                .with_fallback(move || {
                    let ext = ext_fallback.clone();
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .p(px(20.0))
                        .child(icon(IconName::Image, 22.0, p.text_muted))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .child("Could not decode image"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.text_muted)
                                .child("Try opening this file externally."),
                        )
                        .child(
                            div()
                                .id("pv-img-fallback-ext")
                                .mt(px(4.0))
                                .h(px(26.0))
                                .px(px(12.0))
                                .flex()
                                .items_center()
                                .rounded(px(999.0))
                                .bg(p.secondary_container)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.on_secondary_container)
                                .cursor_pointer()
                                .on_click(move |_, w, cx| ext(w, cx))
                                .child("Open externally"),
                        )
                        .into_any_element()
                }),
        );

    let Some(page) = pdf_page else {
        return img_view.into_any_element();
    };

    let nav = div()
        .flex_shrink_0()
        .h(px(38.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .border_t_1()
        .border_color(p.border_subtle)
        .bg(p.bg_pane)
        .child(page_btn(
            p,
            "pv-page-prev",
            "Prev",
            page > 1,
            cb.on_prev_page,
        ))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_secondary)
                .child(format!("Page {page}")),
        )
        .child(page_btn(p, "pv-page-next", "Next", true, cb.on_next_page));

    div()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(img_view)
        .child(nav)
        .into_any_element()
}

fn page_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .h(px(24.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(11.5))
        .text_color(if enabled {
            p.text_primary
        } else {
            p.text_muted
        })
        .child(label);
    if enabled {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    }
    el
}

pub(crate) fn fallback_card(
    p: Palette,
    glyph: IconName,
    title: &'static str,
    detail: String,
    on_download: UiCallback,
    on_external: UiCallback,
) -> impl IntoElement {
    div()
        .flex_1()
        .p(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(44.0))
                .h(px(44.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .child(icon(glyph, 20.0, p.text_secondary)),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child(title),
        )
        .child(
            div()
                .max_w(px(280.0))
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child(detail),
        )
        .child(
            div()
                .mt(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(pill_btn_plain(p, "pv-dl", "Download", on_download))
                .child(pill_btn_plain(
                    p,
                    "pv-open-ext",
                    "Open externally",
                    on_external,
                )),
        )
}

fn pill_btn_plain(
    p: Palette,
    id: &'static str,
    label: &'static str,
    on_click: UiCallback,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_secondary)
        .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}
