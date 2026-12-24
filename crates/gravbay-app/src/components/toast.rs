//! Bottom-right Material You snackbar notification overlay.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
};

use crate::components::chrome_ui::m3_tooltip;
use crate::icons::icon;
use crate::motion::animate_fade_slide;
use crate::state::{Toast, ToastKind};
use crate::theme::Palette;

/// Render an active toast notification in the bottom-right corner with gentle entrance.
pub fn render_toast(
    p: Palette,
    toast: &Toast,
    reduce_motion: bool,
    on_dismiss: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let (bg, fg, accent) = match toast.kind {
        ToastKind::Success => (p.bg_surface, p.text_primary, p.status_success),
        ToastKind::Error => (p.error_container, p.on_error_container, p.status_error),
        ToastKind::Info => (p.bg_surface, p.text_primary, p.primary),
    };

    let pill = div()
        .absolute()
        .bottom(px(44.0))
        .right(px(16.0))
        .max_w(px(440.0))
        .px(px(14.0))
        .py(px(9.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(14.0))
        .bg(bg)
        .border_1()
        .border_color(if matches!(toast.kind, ToastKind::Error) {
            p.status_error
        } else {
            p.border
        })
        .text_size(px(12.0))
        .text_color(fg)
        .child(
            div()
                .w(px(7.0))
                .h(px(7.0))
                .flex_shrink_0()
                .rounded(px(4.0))
                .bg(accent),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .child(toast.message.clone()),
        )
        .child(
            div()
                .id("toast-dismiss")
                .w(px(22.0))
                .h(px(22.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .tooltip(move |w, cx| m3_tooltip(p, "Dismiss", None).build(w, cx))
                .on_click(move |_, window, cx| on_dismiss(window, cx))
                .child(icon(IconName::Close, 12.0, fg)),
        );

    animate_fade_slide(pill, "toast-pill", 180, 6.0, reduce_motion)
}
