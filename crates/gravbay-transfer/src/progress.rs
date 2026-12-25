//! Sliding-window throughput and ETA calculation for active transfers.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::job::{TransferJob, TransferState, TransferSummary};

const DEFAULT_WINDOW: Duration = Duration::from_secs(5);
const BUCKET_WINDOW: Duration = Duration::from_millis(100);

/// Estimates transfer speed (bytes/sec) over a short sliding time window.
#[derive(Debug, Clone)]
pub struct ThroughputTracker {
    window: Duration,
    samples: VecDeque<(Instant, u64)>,
}

impl Default for ThroughputTracker {
    fn default() -> Self {
        Self::new(DEFAULT_WINDOW)
    }
}

impl ThroughputTracker {
    /// Create a tracker averaging byte deltas across `window`.
    #[must_use]
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            samples: VecDeque::new(),
        }
    }

    /// Record `delta_bytes` transferred at `now`, coalescing within `BUCKET_WINDOW`.
    pub fn record(&mut self, delta_bytes: u64, now: Instant) {
        if delta_bytes > 0 {
            if let Some((last_ts, last_bytes)) = self.samples.back_mut() {
                if now.saturating_duration_since(*last_ts) < BUCKET_WINDOW {
                    *last_bytes = last_bytes.saturating_add(delta_bytes);
                    self.prune(now);
                    return;
                }
            }
            self.samples.push_back((now, delta_bytes));
        }
        self.prune(now);
    }

    /// Current smoothed throughput in bytes per second.
    #[must_use]
    pub fn bytes_per_sec(&mut self, now: Instant) -> u64 {
        self.prune(now);
        let total: u64 = self.samples.iter().map(|(_, b)| *b).sum();
        if total == 0 {
            return 0;
        }
        let Some((oldest, _)) = self.samples.front() else {
            return 0;
        };
        let elapsed = now.saturating_duration_since(*oldest).as_secs_f64();
        let divisor = elapsed.max(0.5);
        (total as f64 / divisor).round() as u64
    }

    /// Clear recorded samples (e.g., when all transfers stop).
    pub fn reset(&mut self) {
        self.samples.clear();
    }

    fn prune(&mut self, now: Instant) {
        while let Some((ts, _)) = self.samples.front() {
            if now.saturating_duration_since(*ts) > self.window {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Format a human-readable ETA such as `12s`, `3m 05s`, or `1h 12m`.
#[must_use]
pub fn format_eta(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {:02}m", seconds / 3600, (seconds % 3600) / 60)
    }
}

/// Compute aggregate queue metrics from the current job slice and live speed.
#[must_use]
pub fn summarize_jobs(jobs: &[TransferJob], bytes_per_sec: u64) -> TransferSummary {
    let mut summary = TransferSummary {
        bytes_per_sec,
        ..TransferSummary::default()
    };
    let mut remaining_bytes: u64 = 0;

    for job in jobs {
        match job.state {
            TransferState::Running => {
                summary.active_count += 1;
                summary.total_bytes = summary.total_bytes.saturating_add(job.total_bytes);
                summary.transferred_bytes = summary
                    .transferred_bytes
                    .saturating_add(job.transferred_bytes.min(job.total_bytes));
                remaining_bytes = remaining_bytes
                    .saturating_add(job.total_bytes.saturating_sub(job.transferred_bytes));
            }
            TransferState::Queued => {
                summary.queued_count += 1;
                summary.total_bytes = summary.total_bytes.saturating_add(job.total_bytes);
                summary.transferred_bytes = summary
                    .transferred_bytes
                    .saturating_add(job.transferred_bytes.min(job.total_bytes));
                remaining_bytes = remaining_bytes
                    .saturating_add(job.total_bytes.saturating_sub(job.transferred_bytes));
            }
            TransferState::Failed { .. } => {
                summary.failed_count += 1;
            }
            TransferState::Paused
            | TransferState::Completed
            | TransferState::Skipped
            | TransferState::Cancelled => {}
        }
    }

    if bytes_per_sec > 0 && remaining_bytes > 0 {
        summary.eta_seconds = Some(remaining_bytes.div_ceil(bytes_per_sec));
    }
    summary
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use gravbay_core::RemotePath;

    use super::{format_eta, summarize_jobs, ThroughputTracker};
    use crate::job::{Direction, TransferId, TransferJob, TransferState};

    #[test]
    fn computes_windowed_throughput_and_prunes_old_samples() {
        let mut tracker = ThroughputTracker::new(Duration::from_secs(4));
        let start = Instant::now();
        tracker.record(1024, start);
        tracker.record(1024, start + Duration::from_secs(2));
        assert_eq!(tracker.bytes_per_sec(start + Duration::from_secs(2)), 1024);
        assert_eq!(tracker.bytes_per_sec(start + Duration::from_secs(7)), 0);
    }

    #[test]
    fn coalesces_samples_within_bucket_window() {
        let mut tracker = ThroughputTracker::new(Duration::from_secs(5));
        let start = Instant::now();
        for i in 0..50 {
            tracker.record(100, start + Duration::from_millis(i));
        }
        assert_eq!(tracker.samples.len(), 1);
        assert_eq!(tracker.bytes_per_sec(start + Duration::from_secs(1)), 5000);
    }

    #[test]
    fn summarizes_active_queued_and_eta() {
        let mk = |id: u64, state: TransferState, total: u64, done: u64| TransferJob {
            id: TransferId(id),
            bookmark_id: None,
            direction: Direction::Download,
            local_path: PathBuf::from("file.bin"),
            remote_path: RemotePath::parse("/file.bin").expect("valid path"),
            total_bytes: total,
            transferred_bytes: done,
            bytes_per_sec: 0,
            state,
            attempts: 0,
            multipart_resume: None,
        };
        let jobs = vec![
            mk(1, TransferState::Running, 1000, 400),
            mk(2, TransferState::Queued, 400, 0),
            mk(
                3,
                TransferState::Failed {
                    reason: "net".into(),
                },
                500,
                100,
            ),
            mk(4, TransferState::Completed, 200, 200),
        ];
        let s = summarize_jobs(&jobs, 500);
        assert_eq!(s.active_count, 1);
        assert_eq!(s.queued_count, 1);
        assert_eq!(s.failed_count, 1);
        assert_eq!(s.eta_seconds, Some(2));
        assert_eq!(format_eta(65), "1m 05s");
        assert_eq!(format_eta(3720), "1h 02m");
    }
}
