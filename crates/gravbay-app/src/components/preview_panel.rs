//! Right-side split panel for in-app file preview (image/GIF/PDF/document/text) and editing.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::EditorState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;

use crate::components::chrome_ui::m3_tooltip;
use crate::components::preview_body::{render_preview_body, PreviewBodyCallbacks};
use crate::components::UiCallback;
use crate::icons::{entry_icon, icon};
use crate::motion::animate_fade_slide;
use crate::state::preview::{PreviewContent, PreviewState};
use crate::theme::Palette;

/// Actions emitted by the preview & editor panel header/body.
pub struct PreviewPanelCallbacks {
    pub on_toggle_edit: UiCallback,
    pub on_save: UiCallback,
    pub on_open_external: UiCallback,
    pub on_download: UiCallback,
    pub on_toggle_expand: UiCallback,
    pub on_info: UiCallback,
    pub on_close: UiCallback,
    pub on_prev_page: UiCallback,
    pub on_next_page: UiCallback,
}

/// Render the collapsible right-side preview & in-app editor pane.
pub fn render_preview_panel(
    p: Palette,
    state: &PreviewState,
    editor: Option<&Entity<EditorState>>,
    reduce_motion: bool,
    cb: PreviewPanelCallbacks,
) -> impl IntoElement {
    let width = if state.expanded { 640.0 } else { 420.0 };
    let (entry_glyph, glyph_color) =
        entry_icon(&state.entry, p.folder_amber, p.text_secondary, p.accent);
    let subtitle = format_subtitle(state);

    let header_left = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(icon(entry_glyph, 16.0, glyph_color))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_primary)
                                .truncate()
                                .child(state.entry.name.clone()),
                        )
                        .child(if state.dirty {
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .flex_shrink_0()
                                .rounded(px(3.0))
                                .bg(p.signal_amber)
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.text_muted)
                        .truncate()
                        .child(if state.saving {
                            "Saving…".to_string()
                        } else if state.dirty {
                            format!("{subtitle} · Unsaved")
                        } else {
                            subtitle
                        }),
                ),
        );

    let mut controls = div().flex_shrink_0().flex().items_center().gap(px(3.0));
    if state.is_text_editable() {
        let mode_label = if state.editing { "Preview" } else { "Edit" };
        controls = controls.child(pill_btn(
            p,
            "pv-toggle-edit",
            mode_label,
            state.editing,
            cb.on_toggle_edit,
        ));
        if state.editing {
            controls = controls.child(save_btn(p, state.dirty && !state.saving, cb.on_save));
        }
    }
    let on_external = Rc::new(cb.on_open_external);
    let ext_hdr = on_external.clone();
    controls = controls
        .child(icon_btn(
            p,
            "pv-info",
            IconName::Info,
            "File info",
            cb.on_info,
        ))
        .child(icon_btn(
            p,
            "pv-external",
            IconName::ExternalLink,
            "Open externally",
            Box::new(move |w, cx| ext_hdr(w, cx)),
        ))
        .child(icon_btn(
            p,
            "pv-expand",
            if state.expanded {
                IconName::Minimize2
            } else {
                IconName::Maximize2
            },
            if state.expanded {
                "Collapse preview"
            } else {
                "Expand preview"
            },
            cb.on_toggle_expand,
        ))
        .child(icon_btn(
            p,
            "pv-close",
            IconName::X,
            "Close preview",
            cb.on_close,
        ));

    let header = div()
        .h(px(44.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .child(header_left)
        .child(controls);

    let body = render_preview_body(
        p,
        state,
        editor,
        entry_glyph,
        reduce_motion,
        PreviewBodyCallbacks {
            on_download: cb.on_download,
            on_open_external: on_external,
            on_prev_page: cb.on_prev_page,
            on_next_page: cb.on_next_page,
        },
    );

    let panel = div()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(p.bg_pane)
        .border_l_1()
        .border_color(p.border_subtle)
        .overflow_hidden()
        .child(header)
        .child(body);

    animate_fade_slide(
        panel,
        SharedString::from(format!("preview-panel-{}", state.revision)),
        170,
        8.0,
        reduce_motion,
    )
}

fn format_subtitle(state: &PreviewState) -> String {
    match &state.content {
        PreviewContent::Loading => "Loading…".to_string(),
        PreviewContent::Text {
            language, editable, ..
        } => {
            let size = state
                .entry
                .size
                .map(format_bytes)
                .unwrap_or_else(|| "text".to_string());
            let base = if *language == "plaintext" {
                size
            } else {
                format!("{language} · {size}")
            };
            if *editable {
                base
            } else {
                format!("{base} · Read-only")
            }
        }
        PreviewContent::Image {
            bytes_len,
            pdf_page,
            ..
        } => match pdf_page {
            Some(page) => format!("PDF · Page {page} · {}", format_bytes(*bytes_len)),
            None => format!("Image · {}", format_bytes(*bytes_len)),
        },
        PreviewContent::Binary { .. } => state
            .entry
            .size
            .map(format_bytes)
            .unwrap_or_else(|| "Binary".to_string()),
        PreviewContent::TooLarge { size_bytes, .. } => format_bytes(*size_bytes),
        PreviewContent::Error(_) => "Error".to_string(),
    }
}

fn icon_btn(
    p: Palette,
    id: &'static str,
    glyph: IconName,
    tooltip: &'static str,
    on_click: UiCallback,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .tooltip(move |w, cx| m3_tooltip(p, tooltip, None).build(w, cx))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(icon(glyph, 14.0, p.text_secondary))
}

fn pill_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    active: bool,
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
        .bg(if active {
            p.secondary_container
        } else {
            p.bg_pill_idle
        })
        .border_1()
        .border_color(if active {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active {
            p.on_secondary_container
        } else {
            p.text_secondary
        })
        .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

fn save_btn(p: Palette, enabled: bool, on_click: UiCallback) -> impl IntoElement {
    let (bg, fg) = if enabled {
        (p.primary, p.on_primary)
    } else {
        (p.bg_pill_idle, p.text_muted)
    };
    div()
        .id("pv-save")
        .h(px(26.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| if enabled { s.opacity(0.9) } else { s })
        .cursor_pointer()
        .on_click(move |_, w, cx| {
            if enabled {
                on_click(w, cx);
            }
        })
        .child(icon(IconName::Save, 12.0, fg))
        .child("Save")
}
