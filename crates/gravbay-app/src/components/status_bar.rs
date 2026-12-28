//! Minimal 32 px bottom status bar with item count and live transfer queue pill.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, relative, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::{format_eta, TransferSummary};

use crate::components::status_quota::render_status_quota_pill;
use crate::components::UiCallback;
use crate::icons::icon;
use crate::motion::animate_spin_icon;
use crate::theme::Palette;

/// Render the clean bottom status bar inside the rounded content pane.
#[allow(clippy::too_many_arguments)]
pub fn render_status_bar(
    p: Palette,
    item_count: usize,
    connected: bool,
    quota: Option<&gravbay_core::StorageQuota>,
    summary: &TransferSummary,
    status_text: &str,
    panel_open: bool,
    reduce_motion: bool,
    available_update: Option<&str>,
    on_open_update: UiCallback,
    on_toggle_panel: UiCallback,
) -> impl IntoElement {
    let left_label = if connected {
        let noun = if item_count == 1 { "item" } else { "items" };
        if status_text.is_empty() || status_text == "Ready" {
            format!("{item_count} {noun}")
        } else {
            format!("{item_count} {noun} · {status_text}")
        }
    } else if status_text.is_empty() {
        "Ready".to_string()
    } else {
        status_text.to_string()
    };

    let dot_color = if summary.active_count > 0 {
        p.signal_amber
    } else if summary.failed_count > 0 {
        p.status_error
    } else {
        p.status_success
    };
    let transfer_label = if summary.active_count > 0 || summary.queued_count > 0 {
        let eta = summary
            .eta_seconds
            .map(|s| format!(" · ETA {}", format_eta(s)))
            .unwrap_or_default();
        format!(
            "{} active · {}/s{eta}",
            summary.active_count,
            format_bytes(summary.bytes_per_sec)
        )
    } else if summary.failed_count > 0 {
        format!("{} failed", summary.failed_count)
    } else {
        "Queue".to_string()
    };

    let active_dot = div().w(px(6.0)).h(px(6.0)).rounded(px(3.0)).bg(dot_color);
    let mut toggle = div()
        .id("status-queue-toggle")
        .h(px(22.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_toggle_panel(w, cx))
        .child(if summary.active_count > 0 {
            animate_spin_icon(
                IconName::LoaderCircle,
                11.0,
                p.signal_amber,
                "status-queue-spin",
                reduce_motion,
            )
        } else {
            active_dot.into_any_element()
        })
        .child(transfer_label);

    if summary.active_count > 0 && summary.total_bytes > 0 {
        let frac = summary.progress().clamp(0.0, 1.0);
        toggle = toggle.child(
            div()
                .w(px(48.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(p.bg_hover)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(frac))
                        .rounded(px(2.0))
                        .bg(p.signal_amber),
                ),
        );
    }
    toggle = toggle.child(icon(
        if panel_open {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        },
        12.0,
        p.text_muted,
    ));

    let mut right = div().flex().items_center().gap(px(8.0));
    if let Some(pill) = quota.and_then(|q| render_status_quota_pill(p, q)) {
        right = right.child(pill);
    }
    if let Some(ver) = available_update {
        let badge = div()
            .id("status-update-pill")
            .h(px(20.0))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(999.0))
            .bg(p.primary_container)
            .text_size(px(10.5))
            .text_color(p.on_primary_container)
            .cursor_pointer()
            .on_click(move |_, w, cx| on_open_update(w, cx))
            .child(icon(IconName::ArrowUp, 10.5, p.on_primary_container))
            .child(format!("Update {ver}"));
        right = right.child(badge);
    }
    right = right.child(toggle);

    div()
        .h(px(32.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(p.border_subtle)
        .text_size(px(11.5))
        .text_color(p.text_muted)
        .child(div().flex_1().min_w(px(0.0)).truncate().child(left_label))
        .child(right)
}
