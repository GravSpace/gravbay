//! Transfer job definitions, conflict decision types, and aggregate summary.

use std::path::PathBuf;

use gravbay_core::{MultipartResumeState, RemotePath};
use serde::{Deserialize, Serialize};

/// Unique identifier for a queued transfer job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransferId(pub u64);

/// Direction of a transfer job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    /// Local file uploaded to remote host.
    Upload,
    /// Remote file downloaded to local disk.
    Download,
}

/// Lifecycle state of a transfer job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferState {
    /// Waiting for an available worker slot.
    Queued,
    /// Actively transferring bytes.
    Running,
    /// Paused by the user (retains partial offset).
    Paused,
    /// Finished cleanly.
    Completed,
    /// Skipped due to filename conflict policy.
    Skipped,
    /// Stopped after error; eligible for manual retry.
    Failed {
        /// Safe error message explaining what failed and next step.
        reason: String,
    },
    /// Cancelled by the user.
    Cancelled,
}

/// User choice when resolving a destination filename conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    /// Truncate and replace the destination file.
    Overwrite,
    /// Leave the existing file untouched and mark the job skipped.
    Skip,
    /// Save under a unique suffixed name such as `report (1).pdf`.
    Rename,
    /// Cancel this transfer job.
    Cancel,
}

/// Decision returned from the conflict confirmation modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictDecision {
    /// Selected resolution action.
    pub action: ConflictAction,
    /// Apply this choice to remaining conflicts in the current queue batch.
    pub apply_to_all: bool,
}

/// Conflict details surfaced to the UI while a worker waits for user input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingConflict {
    /// Job awaiting a decision.
    pub job_id: TransferId,
    /// Upload or download.
    pub direction: Direction,
    /// Conflicting file name.
    pub file_name: String,
    /// Source file size in bytes.
    pub source_size: u64,
    /// Existing destination file size in bytes (if known).
    pub existing_size: Option<u64>,
}

/// One upload or download entry in the transfer queue.
#[derive(Debug, Clone)]
pub struct TransferJob {
    /// Job identifier.
    pub id: TransferId,
    /// Optional bookmark ID associated with this job (for resume persistence).
    pub bookmark_id: Option<String>,
    /// Upload or download.
    pub direction: Direction,
    /// Local file path.
    pub local_path: PathBuf,
    /// Remote file path.
    pub remote_path: RemotePath,
    /// Total file size in bytes.
    pub total_bytes: u64,
    /// Bytes transferred so far (offset for resume).
    pub transferred_bytes: u64,
    /// Current per-job speed in bytes per second.
    pub bytes_per_sec: u64,
    /// Current state.
    pub state: TransferState,
    /// Retry attempts consumed so far.
    pub attempts: u32,
    /// Optional persisted S3 multipart upload state for resuming paused uploads.
    pub multipart_resume: Option<MultipartResumeState>,
}

impl TransferJob {
    /// Display file name for UI lists.
    #[must_use]
    pub fn file_name(&self) -> String {
        match self.direction {
            Direction::Upload => self
                .local_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.remote_path.file_name().to_string()),
            Direction::Download => self.remote_path.file_name().to_string(),
        }
    }

    /// Fraction completed in `[0.0, 1.0]`.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.total_bytes == 0 {
            return if self.state == TransferState::Completed {
                1.0
            } else {
                0.0
            };
        }
        let ratio = self.transferred_bytes as f64 / self.total_bytes as f64;
        ratio.clamp(0.0, 1.0) as f32
    }

    /// Whether the job still represents unfinished work that should be persisted.
    #[must_use]
    pub fn is_unfinished(&self) -> bool {
        matches!(
            self.state,
            TransferState::Queued
                | TransferState::Running
                | TransferState::Paused
                | TransferState::Failed { .. }
        )
    }

    /// Transition job state and byte offset from a terminal [`crate::worker::WorkerOutcome`].
    pub fn apply_outcome(&mut self, outcome: crate::worker::WorkerOutcome) {
        self.bytes_per_sec = 0;
        match outcome {
            crate::worker::WorkerOutcome::Completed => {
                self.transferred_bytes = self.total_bytes;
                self.multipart_resume = None;
                self.state = TransferState::Completed;
            }
            crate::worker::WorkerOutcome::Skipped => self.state = TransferState::Skipped,
            crate::worker::WorkerOutcome::Paused(offset) => {
                self.transferred_bytes = offset;
                self.state = TransferState::Paused;
            }
            crate::worker::WorkerOutcome::Cancelled => {
                self.multipart_resume = None;
                self.state = TransferState::Cancelled;
            }
            crate::worker::WorkerOutcome::Failed { reason, offset } => {
                self.transferred_bytes = offset;
                self.state = TransferState::Failed { reason };
            }
        }
    }
}

/// Snapshot shown in the bottom status bar and transfer queue header.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransferSummary {
    /// Number of running transfers.
    pub active_count: usize,
    /// Number of queued transfers waiting for a slot.
    pub queued_count: usize,
    /// Number of failed transfers awaiting manual retry.
    pub failed_count: usize,
    /// Total bytes across unfinished + active jobs.
    pub total_bytes: u64,
    /// Transferred bytes across unfinished + active jobs.
    pub transferred_bytes: u64,
    /// Aggregate speed in bytes per second.
    pub bytes_per_sec: u64,
    /// Estimated remaining seconds across active and queued transfers.
    pub eta_seconds: Option<u64>,
}

impl TransferSummary {
    /// Aggregate progress fraction in `[0.0, 1.0]`.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.transferred_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gravbay_core::RemotePath;

    use super::{Direction, TransferId, TransferJob, TransferState};

    #[test]
    fn computes_clamped_progress() {
        let mut job = TransferJob {
            id: TransferId(1),
            bookmark_id: None,
            direction: Direction::Upload,
            local_path: PathBuf::from("archive.tar.gz"),
            remote_path: RemotePath::parse("/var/www/archive.tar.gz").expect("valid path"),
            total_bytes: 1000,
            transferred_bytes: 250,
            bytes_per_sec: 0,
            state: TransferState::Running,
            attempts: 0,
            multipart_resume: None,
        };
        assert!((job.progress() - 0.25).abs() < f32::EPSILON);

        job.transferred_bytes = 1200;
        assert!((job.progress() - 1.0).abs() < f32::EPSILON);
    }
}
