//! Concurrent transfer queue, resume persistence, progress tracking, and conflict helpers.

#![deny(missing_docs)]

pub mod bandwidth;
pub mod conflict;
pub mod job;
pub mod progress;
pub mod queue;
mod queue_ctrl;
mod queue_hooks;
pub mod retry;
pub mod state_store;
pub mod worker;

#[cfg(test)]
mod queue_tests;

pub use bandwidth::BandwidthLimiter;

pub use conflict::unique_renamed_path;
pub use job::{
    ConflictAction, ConflictDecision, Direction, PendingConflict, TransferId, TransferJob,
    TransferState, TransferSummary,
};
pub use progress::{format_eta, summarize_jobs, ThroughputTracker};
pub use queue::{QueueSnapshot, ReconnectFactory, TransferQueue};
pub use retry::RetryPolicy;
pub use state_store::{PersistedTransfer, TransferStateStore};
pub use worker::{ControlSignal, WorkerOutcome, CHUNK_SIZE};
