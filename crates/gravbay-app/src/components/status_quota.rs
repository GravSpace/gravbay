//! Quiet tonal storage quota pill rendered inside the bottom status bar.

use gpui_kit::{div, px, relative, IntoElement, ParentElement, Styled};
use gravbay_core::entry::format_bytes;
use gravbay_core::StorageQuota;

use crate::theme::Palette;

/// Render a compact quota indicator (`14.2 / 50 GB` + 2 px progress bar) when reported by server.
pub fn render_status_quota_pill(p: Palette, quota: &StorageQuota) -> Option<impl IntoElement> {
    let used = quota.used_bytes?;
    let limit = quota.limit_bytes.filter(|&v| v > 0);
    let label = match limit {
        Some(total) => format!("{} / {}", format_bytes(used), format_bytes(total)),
        None => format!("{} used", format_bytes(used)),
    };
    let frac = limit.map(|total| (used as f64 / total as f64).clamp(0.0, 1.0) as f32);
    let bar_color = match frac {
        Some(f) if f >= 0.95 => p.status_error,
        Some(f) if f >= 0.80 => p.signal_amber,
        _ => p.primary,
    };

    let mut pill = div()
        .h(px(20.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .bg(p.bg_input)
        .text_size(px(10.5))
        .text_color(p.text_secondary)
        .child(label);

    if let Some(f) = frac {
        pill = pill.child(
            div()
                .w(px(36.0))
                .h(px(3.0))
                .rounded(px(2.0))
                .bg(p.bg_hover)
                .overflow_hidden()
                .child(div().h_full().w(relative(f)).rounded(px(2.0)).bg(bar_color)),
        );
    }

    Some(pill)
}
