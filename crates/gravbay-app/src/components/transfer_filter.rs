//! Filter state and tonal chip bar for the bottom transfer queue panel.

use std::rc::Rc;

use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_transfer::{TransferJob, TransferState};

use crate::components::ArgCallback;
use crate::theme::Palette;

/// Preset global speed caps (KiB/s; `None` = unlimited) offered in queue header & Settings.
pub const BANDWIDTH_PRESETS: &[(Option<u64>, &str)] = &[
    (None, "Unlimited"),
    (Some(1024), "1 MB/s"),
    (Some(5120), "5 MB/s"),
    (Some(10240), "10 MB/s"),
    (Some(25600), "25 MB/s"),
];

/// Return a compact label for a configured bandwidth limit in KiB/s.
pub fn bandwidth_pill_label(kbps: Option<u64>) -> String {
    match kbps.filter(|v| *v > 0) {
        None => "No cap".to_string(),
        Some(v) if v >= 1024 && v.is_multiple_of(1024) => format!("{} MB/s", v / 1024),
        Some(v) if v >= 1024 => format!("{:.1} MB/s", v as f64 / 1024.0),
        Some(v) => format!("{v} KB/s"),
    }
}

/// Cycle to the next bandwidth preset when clicking the queue header speed-cap chip.
pub fn next_bandwidth_preset(current: Option<u64>) -> Option<u64> {
    let idx = BANDWIDTH_PRESETS
        .iter()
        .position(|(v, _)| *v == current.filter(|x| *x > 0))
        .unwrap_or(0);
    BANDWIDTH_PRESETS[(idx + 1) % BANDWIDTH_PRESETS.len()].0
}

/// Active status filter applied to the transfer queue job list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferFilter {
    #[default]
    All,
    Active,
    Failed,
    Done,
}

impl TransferFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Active, Self::Failed, Self::Done];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Failed => "Failed",
            Self::Done => "Done",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::All => "tr-filter-all",
            Self::Active => "tr-filter-active",
            Self::Failed => "tr-filter-failed",
            Self::Done => "tr-filter-done",
        }
    }

    pub fn matches(self, state: &TransferState) -> bool {
        match self {
            Self::All => true,
            Self::Active => matches!(
                state,
                TransferState::Running | TransferState::Queued | TransferState::Paused
            ),
            Self::Failed => matches!(state, TransferState::Failed { .. }),
            Self::Done => matches!(
                state,
                TransferState::Completed | TransferState::Skipped | TransferState::Cancelled
            ),
        }
    }

    pub fn count(self, jobs: &[TransferJob]) -> usize {
        jobs.iter().filter(|j| self.matches(&j.state)).count()
    }
}

/// Render the quiet tonal filter chip row above the transfer job list.
pub fn render_transfer_filter_bar(
    p: Palette,
    jobs: &[TransferJob],
    active: TransferFilter,
    on_select: ArgCallback<TransferFilter>,
) -> impl IntoElement {
    let on_select = Rc::new(on_select);
    let mut row = div()
        .w_full()
        .h(px(30.0))
        .px(px(16.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .border_b_1()
        .border_color(p.border_subtle)
        .bg(p.bg_window);

    for f in TransferFilter::ALL {
        let count = f.count(jobs);
        let is_active = f == active;
        let cb = on_select.clone();
        row = row.child(
            div()
                .id(SharedString::from(f.id()))
                .h(px(20.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .rounded(px(999.0))
                .bg(if is_active {
                    p.secondary_container
                } else {
                    p.bg_window
                })
                .text_size(px(11.0))
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if is_active {
                    p.on_secondary_container
                } else {
                    p.text_muted
                })
                .hover(move |s| {
                    if is_active {
                        s
                    } else {
                        s.bg(p.bg_hover)
                    }
                })
                .cursor_pointer()
                .on_click(move |_, w, cx| cb(f, w, cx))
                .child(format!("{} {count}", f.label())),
        );
    }
    row
}
