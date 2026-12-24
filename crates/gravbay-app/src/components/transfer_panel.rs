//! Collapsible bottom transfer queue panel with 4 px Signal Amber progress bars.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::{
    format_eta, Direction, QueueSnapshot, TransferId, TransferJob, TransferState,
};

use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::motion::{animate_bob, animate_fade_slide, animate_pulse, animate_spin_icon};
use crate::theme::Palette;

/// Actions emitted by rows and header controls inside the transfer queue panel.
pub struct TransferPanelCallbacks {
    pub on_pause: ArgCallback<TransferId>,
    pub on_resume: ArgCallback<TransferId>,
    pub on_retry: ArgCallback<TransferId>,
    pub on_cancel: ArgCallback<TransferId>,
    pub on_clear: UiCallback,
    pub on_collapse: UiCallback,
}

/// Render the collapsible bottom transfer drawer (`DESIGN.md` §6–§7).
pub fn render_transfer_panel(
    p: Palette,
    snapshot: &QueueSnapshot,
    reduce_motion: bool,
    cb: TransferPanelCallbacks,
) -> impl IntoElement {
    let summary = &snapshot.summary;
    let header_meta = if summary.active_count > 0 || summary.queued_count > 0 {
        let eta = summary
            .eta_seconds
            .map(|s| format!(" · ETA {}", format_eta(s)))
            .unwrap_or_default();
        format!(
            "{} active · {} queued · {}/s{eta}",
            summary.active_count,
            summary.queued_count,
            format_bytes(summary.bytes_per_sec)
        )
    } else if summary.failed_count > 0 {
        format!("{} failed · ready to retry", summary.failed_count)
    } else {
        format!("{} item(s)", snapshot.jobs.len())
    };

    let mut panel = div()
        .h(px(208.0))
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(p.border_subtle)
        .bg(p.bg_window)
        .child(
            div()
                .h(px(36.0))
                .px(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(p.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_primary)
                                .child("Transfer queue"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text_secondary)
                                .child(header_meta),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(small_btn(p, "tr-clear", "Clear done", cb.on_clear))
                        .child(small_btn(p, "tr-hide", "Hide", cb.on_collapse)),
                ),
        );

    if summary.total_bytes > 0 && (summary.active_count > 0 || summary.queued_count > 0) {
        panel = panel.child(progress_bar(
            p,
            summary.progress(),
            p.signal_amber,
            false,
            "tr-sum-bar",
            reduce_motion,
        ));
    }

    if snapshot.jobs.is_empty() {
        return panel.child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child("Drop files onto the browser or use Upload / Download to start a transfer."),
        );
    }

    let on_pause = Rc::new(cb.on_pause);
    let on_resume = Rc::new(cb.on_resume);
    let on_retry = Rc::new(cb.on_retry);
    let on_cancel = Rc::new(cb.on_cancel);

    let mut list = div()
        .id("tr-scroll")
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .flex()
        .flex_col();

    for job in snapshot.jobs.iter().rev() {
        list = list.child(render_job_row(
            p,
            job,
            reduce_motion,
            on_pause.clone(),
            on_resume.clone(),
            on_retry.clone(),
            on_cancel.clone(),
        ));
    }
    panel.child(list)
}

fn render_job_row(
    p: Palette,
    job: &TransferJob,
    reduce_motion: bool,
    on_pause: Rc<ArgCallback<TransferId>>,
    on_resume: Rc<ArgCallback<TransferId>>,
    on_retry: Rc<ArgCallback<TransferId>>,
    on_cancel: Rc<ArgCallback<TransferId>>,
) -> impl IntoElement {
    let is_running = matches!(job.state, TransferState::Running);
    let is_upload = job.direction == Direction::Upload;
    let dir_glyph = if is_upload {
        IconName::ArrowUp
    } else {
        IconName::ArrowDown
    };
    let bar_color = match job.state {
        TransferState::Running => p.signal_amber,
        TransferState::Completed => p.status_success,
        TransferState::Failed { .. } => p.status_error,
        TransferState::Paused => p.status_warning,
        TransferState::Queued | TransferState::Skipped | TransferState::Cancelled => p.accent,
    };
    let status_text = match &job.state {
        TransferState::Queued => "Queued".to_string(),
        TransferState::Running => {
            if job.bytes_per_sec > 0 {
                format!("{}/s", format_bytes(job.bytes_per_sec))
            } else {
                "Starting…".to_string()
            }
        }
        TransferState::Paused => "Paused".to_string(),
        TransferState::Completed => "Done".to_string(),
        TransferState::Skipped => "Skipped".to_string(),
        TransferState::Cancelled => "Cancelled".to_string(),
        TransferState::Failed { reason } => format!("Failed: {reason}"),
    };
    let bytes_text = format!(
        "{} / {}",
        format_bytes(job.transferred_bytes),
        format_bytes(job.total_bytes)
    );
    let id = job.id;

    let mut controls = div().flex().items_center().gap(px(4.0));
    match job.state {
        TransferState::Running | TransferState::Queued => {
            controls = controls
                .child(row_btn(
                    p,
                    format!("pause-{}", id.0),
                    "Pause",
                    move |w, cx| {
                        on_pause(id, w, cx);
                    },
                ))
                .child(row_btn(
                    p,
                    format!("cancel-{}", id.0),
                    "Cancel",
                    move |w, cx| {
                        on_cancel(id, w, cx);
                    },
                ));
        }
        TransferState::Paused => {
            controls = controls
                .child(row_btn(
                    p,
                    format!("res-{}", id.0),
                    "Resume",
                    move |w, cx| {
                        on_resume(id, w, cx);
                    },
                ))
                .child(row_btn(
                    p,
                    format!("cancel-{}", id.0),
                    "Cancel",
                    move |w, cx| {
                        on_cancel(id, w, cx);
                    },
                ));
        }
        TransferState::Failed { .. } | TransferState::Cancelled => {
            controls = controls.child(row_btn(
                p,
                format!("ret-{}", id.0),
                "Retry",
                move |w, cx| {
                    on_retry(id, w, cx);
                },
            ));
        }
        TransferState::Completed | TransferState::Skipped => {}
    }

    let dir_badge = div()
        .w(px(16.0))
        .h(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(
            dir_glyph,
            12.5,
            if is_running {
                p.signal_amber
            } else {
                p.text_secondary
            },
        ));
    let dir_el = if is_running {
        animate_bob(
            dir_badge,
            SharedString::from(format!("job-bob-{}", id.0)),
            is_upload,
            reduce_motion,
        )
    } else {
        dir_badge.into_any_element()
    };
    let status_el = if is_running && job.bytes_per_sec == 0 {
        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_size(px(11.0))
            .text_color(p.signal_amber)
            .child(animate_spin_icon(
                IconName::LoaderCircle,
                11.0,
                p.signal_amber,
                SharedString::from(format!("job-spin-{}", id.0)),
                reduce_motion,
            ))
            .child(status_text)
            .into_any_element()
    } else {
        div()
            .max_w(px(220.0))
            .text_size(px(11.0))
            .text_color(match job.state {
                TransferState::Failed { .. } => p.status_error,
                TransferState::Completed => p.status_success,
                _ => p.text_secondary,
            })
            .truncate()
            .child(status_text)
            .into_any_element()
    };
    let row = div()
        .px(px(12.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .border_b_1()
        .border_color(p.border)
        .bg(p.bg_surface)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .overflow_hidden()
                        .child(dir_el)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(p.text_primary)
                                .truncate()
                                .child(job.file_name()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.text_secondary)
                                .child(bytes_text),
                        )
                        .child(status_el)
                        .child(controls),
                ),
        )
        .child(progress_bar(
            p,
            job.progress(),
            bar_color,
            is_running && job.total_bytes == 0,
            SharedString::from(format!("job-bar-{}", id.0)),
            reduce_motion,
        ));
    animate_fade_slide(
        div().child(row),
        SharedString::from(format!("job-enter-{}", id.0)),
        170,
        6.0,
        reduce_motion,
    )
}

fn progress_bar(
    p: Palette,
    fraction: f32,
    color: gpui_kit::Rgba,
    indeterminate: bool,
    id: impl Into<gpui_kit::ElementId>,
    reduce_motion: bool,
) -> impl IntoElement {
    let pct = if indeterminate {
        42.0
    } else {
        (fraction.clamp(0.0, 1.0) * 100.0).max(0.0)
    };
    let fill = div()
        .h_full()
        .w(gpui_kit::relative(pct / 100.0))
        .rounded(px(2.0))
        .bg(color);
    let inner = if indeterminate {
        animate_pulse(fill, id, reduce_motion)
    } else {
        fill.into_any_element()
    };
    div()
        .w_full()
        .h(px(4.0))
        .rounded(px(2.0))
        .bg(p.bg_hover)
        .overflow_hidden()
        .child(inner)
}

fn small_btn(
    p: Palette,
    id: &'static str,
    label: &'static str,
    on_click: UiCallback,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.bg_surface)
        .text_size(px(11.0))
        .text_color(p.text_primary)
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

fn row_btn(
    p: Palette,
    id: String,
    label: &'static str,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .h(px(20.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .rounded(px(4.0))
        .border_1()
        .border_color(p.border)
        .bg(p.bg_window)
        .text_size(px(11.0))
        .text_color(p.text_primary)
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}
