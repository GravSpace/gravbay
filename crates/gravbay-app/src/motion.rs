//! Reusable micro-animations respecting the user's `reduce_motion` preference.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, ease_in_out, ease_out_quint, linear, pulsating_between, px, radians, svg, Animation,
    AnimationExt, AnyElement, Div, ElementId, IntoElement, ParentElement, Rgba, SharedString,
    Styled, Transformation,
};

/// Apply a subtle fade-in backdrop animation (instant when `reduce_motion` is true).
pub fn animate_fade(
    el: Div,
    id: impl Into<ElementId>,
    duration_ms: u64,
    reduce_motion: bool,
) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        |this, delta| this.opacity(delta),
    )
    .into_any_element()
}

/// Apply a subtle fade + gentle upward settle (`offset_px` → `0`) for modals, drawers, and toasts.
pub fn animate_fade_slide(
    el: Div,
    id: impl Into<ElementId>,
    duration_ms: u64,
    offset_px: f32,
    reduce_motion: bool,
) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |this, delta| {
            let y = offset_px * (1.0 - delta);
            this.opacity(delta).mt(px(y))
        },
    )
    .into_any_element()
}

/// Apply a gentle pulsing opacity animation for loading states and live status dots.
pub fn animate_pulse(el: Div, id: impl Into<ElementId>, reduce_motion: bool) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(900))
            .repeat()
            .with_easing(pulsating_between(0.38, 1.0)),
        |this, delta| this.opacity(delta),
    )
    .into_any_element()
}

/// Render a smoothly spinning Lucide SVG icon (static when `reduce_motion` is true).
pub fn animate_spin_icon(
    glyph: IconName,
    size: f32,
    color: Rgba,
    id: impl Into<ElementId>,
    reduce_motion: bool,
) -> AnyElement {
    let el = svg()
        .path(glyph.path())
        .flex_shrink_0()
        .size(px(size))
        .text_color(color);
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(850))
            .repeat()
            .with_easing(linear),
        |this, delta| this.with_transformation(Transformation::rotate(radians(delta * TAU))),
    )
    .into_any_element()
}

/// Slide a newly created tab pill gently into place.
pub fn animate_tab_enter(el: Div, tab_id: u64, reduce_motion: bool) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        SharedString::from(format!("tab-enter-{tab_id}")),
        Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
        |this, delta| this.opacity(delta).ml(px(6.0 * (1.0 - delta))),
    )
    .into_any_element()
}

/// Smoothly fade and settle the active workspace pane whenever `switch_seq` increments.
pub fn animate_pane_switch(el: Div, switch_seq: u64, reduce_motion: bool) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    el.with_animation(
        SharedString::from(format!("pane-switch-{switch_seq}")),
        Animation::new(Duration::from_millis(150)).with_easing(ease_out_quint()),
        |this, delta| {
            this.opacity(0.35 + 0.65 * delta)
                .mt(px(5.0 * (1.0 - delta)))
        },
    )
    .into_any_element()
}

/// Gentle vertical bobbing for active upload (`dir_up = true`) or download icons.
pub fn animate_bob(
    el: Div,
    id: impl Into<ElementId>,
    dir_up: bool,
    reduce_motion: bool,
) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    let sign = if dir_up { -1.0 } else { 1.0 };
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(950))
            .repeat()
            .with_easing(ease_in_out),
        move |this, delta| {
            let wave = (delta * TAU).sin();
            this.mt(px(sign * wave * 1.6))
        },
    )
    .into_any_element()
}

/// Subtle fading tonal flash highlighting a newly created, renamed, or pasted row.
pub fn animate_row_highlight(
    el: Div,
    id: impl Into<ElementId>,
    tint: Rgba,
    reduce_motion: bool,
) -> AnyElement {
    if reduce_motion {
        return el.into_any_element();
    }
    let overlay = div()
        .absolute()
        .inset_0()
        .rounded(px(10.0))
        .bg(tint)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(950)).with_easing(ease_out_quint()),
            |this, delta| this.opacity(1.0 - delta),
        );
    el.relative().child(overlay).into_any_element()
}
