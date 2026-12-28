//! Collapsible bottom transfer queue panel with tonal summary header and virtualized rows.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, relative, rgba, uniform_list, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Rgba, StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::{format_eta, QueueSnapshot, TransferId, TransferState, TransferSummary};

use crate::components::transfer_filter::{
    bandwidth_pill_label, render_transfer_filter_bar, TransferFilter,
};
use crate::components::transfer_row::{render_job_row, RowCallbacks};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::theme::Palette;

const PANEL_HEIGHT: f32 = 224.0;
const HEADER_HEIGHT: f32 = 40.0;

/// Actions emitted by rows and header controls inside the transfer queue panel.
pub struct TransferPanelCallbacks {
    pub on_pause: ArgCallback<TransferId>,
    pub on_resume: ArgCallback<TransferId>,
    pub on_retry: ArgCallback<TransferId>,
    pub on_retry_failed: UiCallback,
    pub on_cancel: ArgCallback<TransferId>,
    pub on_remove: ArgCallback<TransferId>,
    pub on_clear: UiCallback,
    pub on_clear_failed: UiCallback,
    pub on_filter: ArgCallback<TransferFilter>,
    pub on_cycle_bandwidth: UiCallback,
    pub on_collapse: UiCallback,
}

/// Render the collapsible bottom transfer drawer.
pub fn render_transfer_panel(
    p: Palette,
    snapshot: &QueueSnapshot,
    filter: TransferFilter,
    bandwidth_limit_kbps: Option<u64>,
    _reduce_motion: bool,
    cb: TransferPanelCallbacks,
) -> impl IntoElement {
    let summary = &snapshot.summary;
    let has_active = summary.active_count > 0 || summary.queued_count > 0;
    let has_clearable = snapshot.jobs.iter().any(|j| {
        matches!(
            j.state,
            TransferState::Completed | TransferState::Skipped | TransferState::Cancelled
        )
    });

    let mut panel = div()
        .w_full()
        .h(px(PANEL_HEIGHT))
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(p.border)
        .bg(p.bg_window)
        .child(render_header(
            p,
            summary,
            snapshot.jobs.len(),
            has_active,
            has_clearable,
            bandwidth_limit_kbps,
            cb.on_retry_failed,
            cb.on_clear,
            cb.on_clear_failed,
            cb.on_cycle_bandwidth,
            cb.on_collapse,
        ));

    if has_active && summary.total_bytes > 0 {
        let pct = (summary.progress().clamp(0.0, 1.0) * 100.0).max(0.0);
        panel = panel.child(
            div()
                .w_full()
                .h(px(3.0))
                .bg(p.bg_hover)
                .child(div().h_full().w(relative(pct / 100.0)).bg(p.signal_amber)),
        );
    }

    if snapshot.jobs.is_empty() {
        return panel.child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(34.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.0))
                        .bg(p.bg_input)
                        .child(icon(IconName::ArrowUpDown, 15.0, p.text_muted)),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child("No active transfers"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child("Drop files onto the browser or use Upload / Download to begin."),
                ),
        );
    }

    let filtered: Vec<_> = snapshot
        .jobs
        .iter()
        .filter(|j| filter.matches(&j.state))
        .cloned()
        .collect();
    let count = filtered.len();
    let row_cb = Rc::new(RowCallbacks {
        on_pause: Rc::new(cb.on_pause),
        on_resume: Rc::new(cb.on_resume),
        on_retry: Rc::new(cb.on_retry),
        on_cancel: Rc::new(cb.on_cancel),
        on_remove: Rc::new(cb.on_remove),
    });
    let jobs = Rc::new(filtered);
    panel = panel.child(render_transfer_filter_bar(
        p,
        &snapshot.jobs,
        filter,
        cb.on_filter,
    ));
    if count == 0 {
        return panel.child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child(format!("No {} transfers", filter.label().to_lowercase())),
        );
    }

    let list = div()
        .id("tr-scroll")
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .child(
            uniform_list("gravbay-transfer-list", count, move |range, _, _| {
                range
                    .map(|idx| {
                        // Show newest jobs first without reversing the backing Vec.
                        let job = &jobs[count - 1 - idx];
                        render_job_row(p, job, &row_cb)
                    })
                    .collect()
            })
            .w_full()
            .h_full(),
        );
    panel.child(list)
}

#[allow(clippy::too_many_arguments)]
fn render_header(
    p: Palette,
    summary: &TransferSummary,
    total_jobs: usize,
    has_active: bool,
    has_clearable: bool,
    bandwidth_limit_kbps: Option<u64>,
    on_retry_failed: UiCallback,
    on_clear: UiCallback,
    on_clear_failed: UiCallback,
    on_cycle_bandwidth: UiCallback,
    on_collapse: UiCallback,
) -> impl IntoElement {
    let mut left = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(icon(
            IconName::ArrowUpDown,
            13.5,
            if has_active {
                p.signal_amber
            } else {
                p.text_muted
            },
        ))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_primary)
                .child("Transfer queue"),
        );

    if summary.active_count > 0 {
        let bg = if p.is_dark {
            rgba(0xF2B84B20)
        } else {
            rgba(0xC985001A)
        };
        left = left.child(status_pill(
            bg,
            p.signal_amber,
            format!("{} active", summary.active_count),
        ));
    }
    if summary.queued_count > 0 {
        left = left.child(status_pill(
            p.bg_input,
            p.text_secondary,
            format!("{} queued", summary.queued_count),
        ));
    }
    if summary.failed_count > 0 {
        left = left.child(status_pill(
            p.error_container,
            p.status_error,
            format!("{} failed", summary.failed_count),
        ));
    }
    if !has_active && summary.failed_count == 0 && total_jobs > 0 {
        left = left.child(status_pill(
            p.bg_input,
            p.text_secondary,
            format!("{total_jobs} item(s)"),
        ));
    }

    let mut right = div().flex().items_center().gap(px(6.0));
    if has_active {
        let speed = format!("{}/s", format_bytes(summary.bytes_per_sec));
        let pct = if summary.total_bytes > 0 {
            format!(
                "{}%",
                (summary.progress().clamp(0.0, 1.0) * 100.0).round() as u32
            )
        } else {
            String::new()
        };
        let mut metrics = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(11.5))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_primary)
                    .child(speed),
            );
        if !pct.is_empty() {
            metrics = metrics.child(div().text_color(p.text_muted).child(format!("· {pct}")));
        }
        if let Some(eta) = summary.eta_seconds {
            metrics = metrics.child(
                div()
                    .text_color(p.text_secondary)
                    .child(format!("· ETA {}", format_eta(eta))),
            );
        }
        right = right
            .child(metrics)
            .child(div().w(px(1.0)).h(px(16.0)).mx(px(4.0)).bg(p.border_subtle));
    }

    if summary.failed_count > 0 {
        right = right
            .child(header_btn(
                p,
                "tr-retry-failed",
                "Retry failed",
                Some(IconName::RefreshCw),
                false,
                false,
                on_retry_failed,
            ))
            .child(header_btn(
                p,
                "tr-clear-failed",
                "Clear failed",
                Some(IconName::Trash),
                false,
                true,
                on_clear_failed,
            ));
    }
    let cap_label = bandwidth_pill_label(bandwidth_limit_kbps);
    right = right
        .child(
            div()
                .id("tr-bw-cap")
                .h(px(26.0))
                .px(px(9.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(if bandwidth_limit_kbps.is_some() {
                    p.primary
                } else {
                    p.border_subtle
                })
                .bg(if bandwidth_limit_kbps.is_some() {
                    p.primary_container
                } else {
                    p.bg_pane
                })
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if bandwidth_limit_kbps.is_some() {
                    p.on_primary_container
                } else {
                    p.text_muted
                })
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_cycle_bandwidth(w, cx))
                .child(cap_label),
        )
        .child(header_btn(
            p,
            "tr-clear",
            "Clear done",
            None,
            !has_clearable,
            false,
            on_clear,
        ))
        .child(header_btn(
            p,
            "tr-hide",
            "Hide",
            Some(IconName::ChevronDown),
            false,
            false,
            on_collapse,
        ));

    div()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .px(px(16.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_pane)
        .child(left)
        .child(right)
}

fn status_pill(bg: Rgba, fg: Rgba, label: String) -> impl IntoElement {
    div()
        .h(px(20.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label)
}

fn header_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    glyph: Option<IconName>,
    muted: bool,
    danger: bool,
    on_click: UiCallback,
) -> impl IntoElement {
    let fg = if danger {
        p.status_error
    } else if muted {
        p.text_muted
    } else {
        p.text_primary
    };
    let mut btn = div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(if danger {
            p.status_error
        } else if muted {
            p.border_subtle
        } else {
            p.border
        })
        .bg(if danger {
            p.error_container
        } else if muted {
            p.bg_pane
        } else {
            p.bg_pill_idle
        })
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx));
    if let Some(g) = glyph {
        btn = btn.child(icon(g, 12.0, fg));
    }
    btn.child(label)
}
