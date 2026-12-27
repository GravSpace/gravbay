//! Full-width transfer queue row component with tonal direction badge and slim progress bar.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, relative, rgba, FontWeight, InteractiveElement, IntoElement, ParentElement, Rgba,
    SharedString, StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::{format_eta, Direction, TransferId, TransferJob, TransferState};

use crate::components::chrome_ui::{m3_tooltip, m3_tooltip_owned};
use crate::components::ArgCallback;
use crate::icons::icon;
use crate::theme::Palette;

/// Fixed height used by `uniform_list` for every transfer row.
pub(crate) const ROW_HEIGHT: f32 = 60.0;

/// Shared callbacks passed to every row rendered inside the virtualized list.
pub(crate) struct RowCallbacks {
    pub on_pause: Rc<ArgCallback<TransferId>>,
    pub on_resume: Rc<ArgCallback<TransferId>>,
    pub on_retry: Rc<ArgCallback<TransferId>>,
    pub on_cancel: Rc<ArgCallback<TransferId>>,
    pub on_remove: Rc<ArgCallback<TransferId>>,
}

/// Render a single full-width transfer row aligned with Gravbay's M3 tonal palette.
pub(crate) fn render_job_row(p: Palette, job: &TransferJob, cb: &RowCallbacks) -> impl IntoElement {
    let is_running = matches!(job.state, TransferState::Running);
    let is_completed = matches!(job.state, TransferState::Completed);
    let is_failed = matches!(job.state, TransferState::Failed { .. });
    let is_paused = matches!(job.state, TransferState::Paused);
    let bar_color = state_color(p, &job.state);
    let badge_bg = state_badge_bg(p, &job.state);
    let dir_glyph = if job.direction == Direction::Upload {
        IconName::ArrowUp
    } else {
        IconName::ArrowDown
    };
    let subtitle = format_subtitle(job);
    let subtitle_color = if is_failed {
        p.status_error
    } else {
        p.text_secondary
    };
    let pct = (job.progress().clamp(0.0, 1.0) * 100.0).round() as u32;
    let show_pct = is_running || is_paused || matches!(job.state, TransferState::Queued);

    let mut row = div()
        .id(SharedString::from(format!("tr-row-{}", job.id.0)))
        .w_full()
        .h(px(ROW_HEIGHT))
        .px(px(16.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(6.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_pane)
        .hover(move |s| s.bg(p.bg_hover));

    if let TransferState::Failed { reason } = &job.state {
        let tip = reason.clone();
        row = row.tooltip(move |w, cx| m3_tooltip_owned(p, tip.clone()).build(w, cx));
    }

    let left = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(30.0))
                .h(px(30.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.0))
                .bg(badge_bg)
                .child(icon(dir_glyph, 14.0, bar_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(job.file_name()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(subtitle_color)
                        .truncate()
                        .child(subtitle),
                ),
        );

    let mut right = div().flex_shrink_0().flex().items_center().gap(px(8.0));
    if show_pct && job.total_bytes > 0 {
        right = right.child(
            div()
                .min_w(px(32.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if is_running {
                    p.signal_amber
                } else {
                    p.text_secondary
                })
                .child(format!("{pct}%")),
        );
    } else if is_completed {
        right = right.child(
            div()
                .w(px(20.0))
                .h(px(20.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .bg(badge_bg)
                .child(icon(IconName::Check, 11.5, p.status_success)),
        );
    }
    right = right.child(render_controls(p, job, cb));

    row.child(
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(14.0))
            .child(left)
            .child(right),
    )
    .child(div().w_full().pl(px(42.0)).child(progress_track(
        p,
        job.progress(),
        bar_color,
        is_running && job.total_bytes == 0,
    )))
}

fn render_controls(p: Palette, job: &TransferJob, cb: &RowCallbacks) -> impl IntoElement {
    let id = job.id;
    let mut controls = div().flex().items_center().gap(px(4.0));
    match job.state {
        TransferState::Running | TransferState::Queued => {
            let on_pause = cb.on_pause.clone();
            let on_cancel = cb.on_cancel.clone();
            controls = controls
                .child(action_pill(
                    p,
                    format!("pause-{}", id.0),
                    "Pause",
                    None,
                    false,
                    move |w, cx| on_pause(id, w, cx),
                ))
                .child(dismiss_icon_btn(
                    p,
                    format!("cancel-{}", id.0),
                    "Cancel",
                    move |w, cx| {
                        on_cancel(id, w, cx);
                    },
                ));
        }
        TransferState::Paused => {
            let on_resume = cb.on_resume.clone();
            let on_cancel = cb.on_cancel.clone();
            controls = controls
                .child(action_pill(
                    p,
                    format!("res-{}", id.0),
                    "Resume",
                    None,
                    true,
                    move |w, cx| on_resume(id, w, cx),
                ))
                .child(dismiss_icon_btn(
                    p,
                    format!("cancel-{}", id.0),
                    "Cancel",
                    move |w, cx| {
                        on_cancel(id, w, cx);
                    },
                ));
        }
        TransferState::Failed { .. } | TransferState::Cancelled => {
            let on_retry = cb.on_retry.clone();
            let on_remove = cb.on_remove.clone();
            controls = controls
                .child(action_pill(
                    p,
                    format!("ret-{}", id.0),
                    "Retry",
                    Some(IconName::RefreshCw),
                    false,
                    move |w, cx| on_retry(id, w, cx),
                ))
                .child(dismiss_icon_btn(
                    p,
                    format!("rem-{}", id.0),
                    "Remove",
                    move |w, cx| on_remove(id, w, cx),
                ));
        }
        TransferState::Completed | TransferState::Skipped => {}
    }
    controls
}

fn action_pill(
    p: Palette,
    id: String,
    label: &'static str,
    glyph: Option<IconName>,
    accent: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let fg = if accent {
        p.on_primary_container
    } else {
        p.text_primary
    };
    let mut btn = div()
        .id(SharedString::from(id))
        .h(px(24.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(if accent {
            p.border_pill_active
        } else {
            p.border
        })
        .bg(if accent {
            p.primary_container
        } else {
            p.bg_pill_idle
        })
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| {
            if accent {
                s.bg(p.bg_selected)
            } else {
                s.bg(p.bg_hover)
            }
        })
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx));
    if let Some(g) = glyph {
        btn = btn.child(icon(g, 11.0, fg));
    }
    btn.child(label)
}

fn dismiss_icon_btn(
    p: Palette,
    id: String,
    tip: &'static str,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .w(px(24.0))
        .h(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .hover(move |s| s.bg(p.error_container))
        .cursor_pointer()
        .tooltip(move |w, cx| m3_tooltip(p, tip, None).build(w, cx))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(icon(IconName::X, 12.5, p.text_muted))
}

fn progress_track(p: Palette, fraction: f32, color: Rgba, indeterminate: bool) -> impl IntoElement {
    let pct = if indeterminate {
        38.0
    } else {
        (fraction.clamp(0.0, 1.0) * 100.0).max(0.0)
    };
    div()
        .w_full()
        .h(px(4.0))
        .rounded(px(999.0))
        .bg(p.bg_hover)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(pct / 100.0))
                .rounded(px(999.0))
                .bg(color),
        )
}

fn state_color(p: Palette, state: &TransferState) -> Rgba {
    match state {
        TransferState::Running => p.signal_amber,
        TransferState::Completed => p.status_success,
        TransferState::Failed { .. } => p.status_error,
        TransferState::Paused => p.status_warning,
        TransferState::Queued => p.primary,
        TransferState::Skipped | TransferState::Cancelled => p.text_muted,
    }
}

fn state_badge_bg(p: Palette, state: &TransferState) -> Rgba {
    match state {
        TransferState::Running => {
            if p.is_dark {
                rgba(0xF2B84B20)
            } else {
                rgba(0xC985001A)
            }
        }
        TransferState::Completed => {
            if p.is_dark {
                rgba(0x7DDCA51F)
            } else {
                rgba(0x16794B18)
            }
        }
        TransferState::Failed { .. } => p.error_container,
        TransferState::Paused => {
            if p.is_dark {
                rgba(0xF2C96B1A)
            } else {
                rgba(0xA66D0014)
            }
        }
        _ => p.bg_input,
    }
}

fn format_subtitle(job: &TransferJob) -> String {
    let bytes = format!(
        "{} / {}",
        format_bytes(job.transferred_bytes),
        format_bytes(job.total_bytes)
    );
    match &job.state {
        TransferState::Queued => {
            if job.total_bytes > 0 {
                format!("Queued · {}", format_bytes(job.total_bytes))
            } else {
                "Queued".to_string()
            }
        }
        TransferState::Running => {
            if let Some(secs) = job
                .total_bytes
                .checked_sub(job.transferred_bytes)
                .and_then(|rem| rem.checked_div(job.bytes_per_sec))
            {
                let eta = if job.total_bytes > 0 {
                    format!(" · ETA {}", format_eta(secs))
                } else {
                    String::new()
                };
                format!("{bytes} · {}/s{eta}", format_bytes(job.bytes_per_sec))
            } else if job.bytes_per_sec > 0 {
                format!("{bytes} · {}/s", format_bytes(job.bytes_per_sec))
            } else {
                format!("{bytes} · Starting…")
            }
        }
        TransferState::Paused => format!("Paused · {bytes}"),
        TransferState::Completed => {
            let size = job.total_bytes.max(job.transferred_bytes);
            format!("Completed · {}", format_bytes(size))
        }
        TransferState::Skipped => "Skipped · already exists".to_string(),
        TransferState::Cancelled => format!("Cancelled · {bytes}"),
        TransferState::Failed { reason } => reason.clone(),
    }
}
