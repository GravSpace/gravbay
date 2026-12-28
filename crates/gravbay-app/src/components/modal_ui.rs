//! Shared animated modal shell, buttons, segmented controls, and dark/light form fields.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    div, px, rgba, AnyElement, App, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::components::UiCallback;
use crate::icons::{icon, svg_icon};
use crate::motion::{animate_fade, animate_fade_slide};
use crate::theme::Palette;

/// Configuration header for `modal_shell`.
pub struct ModalHeader {
    pub title: &'static str,
    pub subtitle: Option<SharedString>,
    pub glyph: Option<IconName>,
    pub icon_color: Option<gpui_kit::Rgba>,
    pub width: f32,
    pub reduce_motion: bool,
    pub anim_id: &'static str,
}

/// Render a centered, softly animated obsidian/porcelain dialog over a dimmed backdrop.
pub fn modal_shell(
    p: Palette,
    header: ModalHeader,
    on_close: Option<UiCallback>,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    modal_shell_inner(p, header, None, None, on_close, body, footer)
}

/// Variant of [`modal_shell`] accepting a bundled SVG asset path for the header glyph.
pub fn modal_shell_svg(
    p: Palette,
    header: ModalHeader,
    svg_path: &'static str,
    on_close: Option<UiCallback>,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    modal_shell_inner(p, header, Some(svg_path), None, on_close, body, footer)
}

/// Variant of [`modal_shell_svg`] with a custom tonal container tint for the header icon box.
pub fn modal_shell_svg_tinted(
    p: Palette,
    header: ModalHeader,
    svg_path: &'static str,
    icon_bg: gpui_kit::Rgba,
    on_close: Option<UiCallback>,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    modal_shell_inner(
        p,
        header,
        Some(svg_path),
        Some(icon_bg),
        on_close,
        body,
        footer,
    )
}

const MODAL_BACKDROP_PAD: f32 = 24.0;
const MODAL_CHROME_H: f32 = 180.0;

#[derive(IntoElement)]
struct ModalShell {
    p: Palette,
    header: ModalHeader,
    custom_svg: Option<&'static str>,
    icon_bg: Option<gpui_kit::Rgba>,
    on_close: Option<UiCallback>,
    body: AnyElement,
    footer: AnyElement,
}

fn modal_shell_inner(
    p: Palette,
    header: ModalHeader,
    custom_svg: Option<&'static str>,
    icon_bg: Option<gpui_kit::Rgba>,
    on_close: Option<UiCallback>,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    ModalShell {
        p,
        header,
        custom_svg,
        icon_bg,
        on_close,
        body: body.into_any_element(),
        footer: footer.into_any_element(),
    }
}

impl RenderOnce for ModalShell {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let ModalShell {
            p,
            header,
            custom_svg,
            icon_bg,
            on_close,
            body,
            footer,
        } = self;
        let view_h = f32::from(window.viewport_size().height);
        let card_max_h = (view_h - MODAL_BACKDROP_PAD * 2.0).max(200.0);
        let body_max_h = (card_max_h - MODAL_CHROME_H).max(120.0);

        let close_btn = on_close.map(|cb| {
        div()
            .id("modal-close-x")
            .w(px(28.0))
            .h(px(28.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.0))
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| cb(w, cx))
            .child(icon(IconName::X, 14.0, p.text_secondary))
    });

    let mut title_col = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child(header.title),
        );
    if let Some(sub) = header.subtitle {
        title_col = title_col.child(
            div()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .truncate()
                .child(sub),
        );
    }

    let mut head_row = div().flex().items_start().justify_between().gap(px(12.0));
    let header_icon = if let Some(path) = custom_svg {
        let tint = header.icon_color.unwrap_or(p.text_secondary);
        Some(svg_icon(path, 16.0, tint).into_any_element())
    } else {
        header.glyph.map(|glyph| {
            let tint = header.icon_color.unwrap_or(p.text_secondary);
            icon(glyph, 16.0, tint).into_any_element()
        })
    };
    if let Some(el) = header_icon {
        let box_bg = icon_bg.unwrap_or(p.bg_pill_idle);
        let box_border = if icon_bg.is_some() {
            p.border_pill_active
        } else {
            p.border_subtle
        };
        head_row = head_row.child(
            div()
                .w(px(36.0))
                .h(px(36.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.0))
                .bg(box_bg)
                .border_1()
                .border_color(box_border)
                .child(el),
        );
    }
    head_row = head_row.child(title_col);
    if let Some(btn) = close_btn {
        head_row = head_row.child(btn);
    }

    let body_scroll = div()
        .w_full()
        .max_h(px(body_max_h))
        .px(px(20.0))
        .py(px(2.0))
        .overflow_y_scrollbar()
        .id(SharedString::from(format!("modal-body-{}", header.anim_id)))
        .child(body);

    let card = div()
        .w(px(header.width))
        .max_w_full()
        .max_h(px(card_max_h))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .rounded(px(24.0))
        .bg(p.bg_surface)
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .child(head_row.flex_shrink_0().px(px(20.0)))
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .px(px(20.0))
                .child(div().h(px(1.0)).w_full().bg(p.border_subtle)),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_hidden()
                .my(px(-2.0))
                .child(body_scroll),
        )
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .px(px(20.0))
                .child(div().h(px(1.0)).w_full().bg(p.border_subtle)),
        )
        .child(div().flex_shrink_0().px(px(20.0)).child(footer));

    let animated_card = animate_fade_slide(
        card,
        SharedString::from(format!("modal-card-{}", header.anim_id)),
        180,
        10.0,
        header.reduce_motion,
    );

    let backdrop = div()
        .absolute()
        .inset_0()
        .p(px(MODAL_BACKDROP_PAD))
        .overflow_hidden()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(if p.is_dark {
            rgba(0x00000099)
        } else {
            rgba(0x0B0C0F4D)
        })
        .child(animated_card);

    animate_fade(
        backdrop,
        SharedString::from(format!("modal-bg-{}", header.anim_id)),
        140,
        header.reduce_motion,
    )
    }
}

/// Consistent dialog action button (32 px height, cohesive dark/light hierarchy).
pub fn dialog_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    primary: bool,
    danger: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let (bg, fg, border) = if danger {
        (p.error_container, p.on_error_container, p.error_container)
    } else if primary {
        (p.primary, p.on_primary, p.primary)
    } else {
        (p.bg_pill_idle, p.text_primary, p.border_subtle)
    };
    div()
        .id(id)
        .h(px(34.0))
        .px(px(18.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| {
            if danger {
                s.opacity(0.9)
            } else if primary {
                s.opacity(0.92)
            } else {
                s.bg(p.bg_hover).border_color(p.border)
            }
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

/// Monochrome input field matching Gravbay's obsidian/porcelain system.
pub fn field_row(p: Palette, title: &'static str, state: &Entity<InputState>) -> impl IntoElement {
    input_field_row(p, title, state, false)
}

/// Password/secret field with built-in reveal toggle.
pub fn password_field_row(
    p: Palette,
    title: &'static str,
    state: &Entity<InputState>,
) -> impl IntoElement {
    input_field_row(p, title, state, true)
}

fn input_field_row(
    p: Palette,
    title: &'static str,
    state: &Entity<InputState>,
    mask_toggle: bool,
) -> impl IntoElement {
    let mut input = Input::new(state)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .h_full();
    if mask_toggle {
        input = input.mask_toggle();
    }
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(label_text(p, title))
        .child(
            div()
                .h(px(34.0))
                .px(px(2.0))
                .flex()
                .items_center()
                .rounded(px(12.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border)
                .child(input),
        )
}

/// Subtle uppercase-free field label in sentence case.
pub fn label_text(p: Palette, text: &'static str) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_secondary)
        .child(text)
}

/// Monochrome segmented pill track matching the tab bar and sidebar language.
pub fn segmented_item(
    p: Palette,
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let transparent = rgba(0x00000000);
    div()
        .id(id)
        .flex_1()
        .h(px(28.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .border_1()
        .border_color(if active {
            p.border_pill_active
        } else {
            transparent
        })
        .bg(if active {
            p.secondary_container
        } else {
            transparent
        })
        .text_size(px(12.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            p.on_secondary_container
        } else {
            p.text_secondary
        })
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(p.bg_hover).text_color(p.text_primary)
            }
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

/// Segmented control container holding equal-width pill options.
pub fn segmented_track(p: Palette, items: impl IntoElement) -> impl IntoElement {
    div()
        .p(px(3.0))
        .flex()
        .items_center()
        .gap(px(2.0))
        .rounded(px(999.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(items)
}

/// Clean checkbox card with Lucide `Check` glyph for boolean form options.
pub fn checkbox_card(
    p: Palette,
    id: &'static str,
    label: &'static str,
    enabled: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(34.0))
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(if enabled {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .bg(if enabled { p.bg_pill_idle } else { p.bg_input })
        .text_size(px(12.5))
        .text_color(if enabled {
            p.text_primary
        } else {
            p.text_secondary
        })
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(
            div()
                .w(px(15.0))
                .h(px(15.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .border_1()
                .border_color(if enabled {
                    p.primary
                } else {
                    p.border_pill_active
                })
                .bg(if enabled { p.primary } else { rgba(0x00000000) })
                .child(if enabled {
                    icon(IconName::Check, 10.0, p.on_primary).into_any_element()
                } else {
                    div().into_any_element()
                }),
        )
        .child(label)
}
