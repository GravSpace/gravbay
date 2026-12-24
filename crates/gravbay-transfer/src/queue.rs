//! Concurrent transfer queue scheduler with pause/resume, conflicts, and persistence.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gravbay_core::config::DEFAULT_CONCURRENCY;
use gravbay_core::{ConflictRule, RemoteFs, RemotePath};
use tokio::runtime::Handle;
use tokio::sync::{oneshot, Notify};

use crate::job::{
    ConflictAction, ConflictDecision, Direction, PendingConflict, TransferId, TransferJob,
    TransferState, TransferSummary,
};
use crate::progress::{summarize_jobs, ThroughputTracker};
use crate::retry::RetryPolicy;
use crate::state_store::TransferStateStore;
use crate::worker::{run_job, ControlSignal, WorkerHooks, WorkerOutcome};

/// Immutable snapshot consumed by the GPUI thread (~10 Hz).
#[derive(Debug, Clone, Default)]
pub struct QueueSnapshot {
    /// Current jobs in queue order.
    pub jobs: Vec<TransferJob>,
    /// Aggregated counts, bytes, speed, and ETA.
    pub summary: TransferSummary,
    /// First conflict awaiting user resolution, if any.
    pub pending_conflict: Option<PendingConflict>,
}

struct ConflictWaiter {
    prompt: PendingConflict,
    tx: oneshot::Sender<ConflictDecision>,
}

struct QueueInner {
    next_id: u64,
    jobs: Vec<TransferJob>,
    signals: HashMap<TransferId, Arc<ControlSignal>>,
    trackers: HashMap<TransferId, ThroughputTracker>,
    global_tracker: ThroughputTracker,
    conflicts: Vec<ConflictWaiter>,
    fs: Option<Arc<dyn RemoteFs>>,
    bookmark_id: Option<String>,
    max_concurrent: usize,
    default_conflict_rule: ConflictRule,
    batch_conflict_override: Option<ConflictRule>,
    retry: RetryPolicy,
    state_path: Option<PathBuf>,
    dirty: bool,
}

/// Thread-safe handle to Gravbay's background transfer queue.
#[derive(Clone)]
pub struct TransferQueue {
    inner: Arc<Mutex<QueueInner>>,
    wake: Arc<Notify>,
    runtime: Handle,
}

impl TransferQueue {
    /// Create a queue bound to `runtime`, optionally restoring unfinished jobs from `state_path`.
    #[must_use]
    pub fn new(
        runtime: Handle,
        max_concurrent: usize,
        default_conflict_rule: ConflictRule,
        retry: RetryPolicy,
        state_path: Option<PathBuf>,
    ) -> Self {
        let restored = state_path
            .as_deref()
            .and_then(|p| TransferStateStore::load_from(p).ok())
            .unwrap_or_default();
        let next_id = restored
            .iter()
            .map(|j| j.id.0)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let inner = QueueInner {
            next_id,
            jobs: restored,
            signals: HashMap::new(),
            trackers: HashMap::new(),
            global_tracker: ThroughputTracker::default(),
            conflicts: Vec::new(),
            fs: None,
            bookmark_id: None,
            max_concurrent: max_concurrent.max(1).min(DEFAULT_CONCURRENCY.max(16)),
            default_conflict_rule,
            batch_conflict_override: None,
            retry,
            state_path,
            dirty: false,
        };
        let queue = Self {
            inner: Arc::new(Mutex::new(inner)),
            wake: Arc::new(Notify::new()),
            runtime,
        };
        queue.spawn_scheduler();
        queue
    }

    /// Update the active remote session used for queued jobs.
    pub fn set_session(&self, bookmark_id: Option<String>, fs: Option<Arc<dyn RemoteFs>>) {
        if let Ok(mut g) = self.inner.lock() {
            g.bookmark_id = bookmark_id;
            g.fs = fs;
        }
        self.wake.notify_one();
    }

    /// Update the maximum number of simultaneous transfers at runtime (clamped to `1..=16`).
    pub fn set_max_concurrent(&self, max_concurrent: usize) {
        if let Ok(mut g) = self.inner.lock() {
            g.max_concurrent = max_concurrent.clamp(1, DEFAULT_CONCURRENCY.max(16));
        }
        self.wake.notify_one();
    }

    /// Update the default file conflict policy for upcoming conflicts.
    pub fn set_default_conflict_rule(&self, rule: ConflictRule) {
        if let Ok(mut g) = self.inner.lock() {
            g.default_conflict_rule = rule;
        }
    }

    /// Queue a local-to-remote upload.
    pub fn enqueue_upload(
        &self,
        local_path: PathBuf,
        remote_path: RemotePath,
        total_bytes: u64,
    ) -> TransferId {
        self.enqueue(Direction::Upload, local_path, remote_path, total_bytes)
    }

    /// Queue a remote-to-local download.
    pub fn enqueue_download(
        &self,
        remote_path: RemotePath,
        local_path: PathBuf,
        total_bytes: u64,
    ) -> TransferId {
        self.enqueue(Direction::Download, local_path, remote_path, total_bytes)
    }

    fn enqueue(
        &self,
        direction: Direction,
        local_path: PathBuf,
        remote_path: RemotePath,
        total_bytes: u64,
    ) -> TransferId {
        let id = if let Ok(mut g) = self.inner.lock() {
            let id = TransferId(g.next_id);
            g.next_id = g.next_id.saturating_add(1);
            let bookmark_id = g.bookmark_id.clone();
            g.jobs.push(TransferJob {
                id,
                bookmark_id,
                direction,
                local_path,
                remote_path,
                total_bytes,
                transferred_bytes: 0,
                bytes_per_sec: 0,
                state: TransferState::Queued,
                attempts: 0,
                multipart_resume: None,
            });
            g.dirty = true;
            id
        } else {
            TransferId(0)
        };
        self.wake.notify_one();
        id
    }

    /// Pause a queued or running job (retaining its offset).
    pub fn pause(&self, id: TransferId) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(sig) = g.signals.get(&id) {
                sig.pause();
            }
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == id) {
                if job.state == TransferState::Queued {
                    job.state = TransferState::Paused;
                    g.dirty = true;
                }
            }
        }
    }

    /// Resume a paused job from its stored offset.
    pub fn resume(&self, id: TransferId) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == id) {
                if job.state == TransferState::Paused {
                    job.state = TransferState::Queued;
                    job.attempts = 0;
                    g.dirty = true;
                }
            }
        }
        self.wake.notify_one();
    }

    /// Retry a failed or cancelled job.
    pub fn retry(&self, id: TransferId) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == id) {
                if matches!(
                    job.state,
                    TransferState::Failed { .. } | TransferState::Cancelled
                ) {
                    job.state = TransferState::Queued;
                    job.attempts = 0;
                    g.dirty = true;
                }
            }
        }
        self.wake.notify_one();
    }

    /// Cancel a queued, running, or paused job.
    pub fn cancel(&self, id: TransferId) {
        let mut abort_target = None;
        if let Ok(mut g) = self.inner.lock() {
            if let Some(sig) = g.signals.get(&id) {
                sig.cancel();
            }
            if let Some(pos) = g.conflicts.iter().position(|c| c.prompt.job_id == id) {
                let waiter = g.conflicts.remove(pos);
                let _ = waiter.tx.send(ConflictDecision {
                    action: ConflictAction::Cancel,
                    apply_to_all: false,
                });
            }
            let fs_opt = g.fs.clone();
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == id) {
                if matches!(job.state, TransferState::Queued | TransferState::Paused) {
                    if let (Some(fs), Some(st)) = (fs_opt, job.multipart_resume.take()) {
                        abort_target = Some((fs, job.remote_path.clone(), st.upload_id));
                    }
                    job.state = TransferState::Cancelled;
                    job.bytes_per_sec = 0;
                    g.dirty = true;
                }
            }
        }
        if let Some((fs, path, upload_id)) = abort_target {
            self.runtime.spawn(async move {
                let _ = fs.abort_multipart_upload(&path, &upload_id).await;
            });
        }
    }

    /// Remove completed, skipped, and cancelled jobs from the list.
    pub fn clear_completed(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.jobs.retain(|j| {
                !matches!(
                    j.state,
                    TransferState::Completed | TransferState::Skipped | TransferState::Cancelled
                )
            });
            g.dirty = true;
        }
    }

    /// Answer the active conflict prompt for `job_id`.
    pub fn resolve_conflict(&self, job_id: TransferId, decision: ConflictDecision) {
        if let Ok(mut g) = self.inner.lock() {
            if decision.apply_to_all {
                g.batch_conflict_override = match decision.action {
                    ConflictAction::Overwrite => Some(ConflictRule::Overwrite),
                    ConflictAction::Skip => Some(ConflictRule::Skip),
                    ConflictAction::Rename => Some(ConflictRule::Rename),
                    ConflictAction::Cancel => None,
                };
            }
            if let Some(pos) = g.conflicts.iter().position(|c| c.prompt.job_id == job_id) {
                let waiter = g.conflicts.remove(pos);
                let _ = waiter.tx.send(decision);
            }
        }
    }

    /// Read a point-in-time snapshot for rendering the UI.
    #[must_use]
    pub fn snapshot(&self) -> QueueSnapshot {
        let Ok(mut g) = self.inner.lock() else {
            return QueueSnapshot::default();
        };
        let now = Instant::now();
        let active = g
            .jobs
            .iter()
            .filter(|j| j.state == TransferState::Running)
            .count();
        let global_bps = if active == 0 {
            g.global_tracker.reset();
            0
        } else {
            g.global_tracker.bytes_per_sec(now)
        };
        let inner = &mut *g;
        for job in &mut inner.jobs {
            if job.state == TransferState::Running {
                job.bytes_per_sec = inner
                    .trackers
                    .get_mut(&job.id)
                    .map(|t| t.bytes_per_sec(now))
                    .unwrap_or(0);
            } else {
                job.bytes_per_sec = 0;
            }
        }
        let summary = summarize_jobs(&g.jobs, global_bps);
        let pending_conflict = g.conflicts.first().map(|c| c.prompt.clone());
        QueueSnapshot {
            jobs: g.jobs.clone(),
            summary,
            pending_conflict,
        }
    }

    /// Persist unfinished jobs to TOML if modified since the last save.
    pub fn persist_if_dirty(&self) {
        let snapshot = if let Ok(mut g) = self.inner.lock() {
            if !g.dirty {
                return;
            }
            g.dirty = false;
            g.state_path.clone().map(|p| (p, g.jobs.clone()))
        } else {
            None
        };
        if let Some((path, jobs)) = snapshot {
            let _ = TransferStateStore::save_to(&path, &jobs);
        }
    }

    fn spawn_scheduler(&self) {
        let inner = Arc::clone(&self.inner);
        let wake = Arc::clone(&self.wake);
        let rt = self.runtime.clone();
        self.runtime.spawn(async move {
            loop {
                let launched = dispatch_ready(&inner, &wake, &rt);
                if launched == 0 {
                    wake.notified().await;
                }
            }
        });
    }
}

fn dispatch_ready(inner: &Arc<Mutex<QueueInner>>, wake: &Arc<Notify>, rt: &Handle) -> usize {
    let mut to_launch = Vec::new();
    if let Ok(mut g) = inner.lock() {
        let Some(fs) = g.fs.clone() else {
            return 0;
        };
        let running = g
            .jobs
            .iter()
            .filter(|j| j.state == TransferState::Running)
            .count();
        let avail = g.max_concurrent.saturating_sub(running);
        if avail == 0 {
            return 0;
        }
        let rule = g.batch_conflict_override.unwrap_or(g.default_conflict_rule);
        let retry = g.retry;
        let inner = &mut *g;
        for job in &mut inner.jobs {
            if to_launch.len() >= avail {
                break;
            }
            if job.state == TransferState::Queued {
                job.state = TransferState::Running;
                let sig = Arc::new(ControlSignal::default());
                inner.signals.insert(job.id, Arc::clone(&sig));
                inner.trackers.insert(job.id, ThroughputTracker::default());
                inner.dirty = true;
                to_launch.push((Arc::clone(&fs), job.clone(), rule, retry, sig));
            }
        }
        if running == 0 && to_launch.is_empty() {
            g.batch_conflict_override = None;
        }
    }
    let count = to_launch.len();
    for (fs, job, rule, retry, sig) in to_launch {
        let inner_c = Arc::clone(inner);
        let wake_c = Arc::clone(wake);
        rt.spawn(async move {
            let id = job.id;
            let mut hooks = QueueHooks {
                id,
                inner: Arc::clone(&inner_c),
            };
            let outcome = run_job(fs, job, rule, retry, sig, &mut hooks).await;
            apply_outcome(&inner_c, id, outcome);
            wake_c.notify_one();
        });
    }
    count
}

struct QueueHooks {
    id: TransferId,
    inner: Arc<Mutex<QueueInner>>,
}

impl WorkerHooks for QueueHooks {
    fn ask_conflict(&mut self, prompt: PendingConflict) -> oneshot::Receiver<ConflictDecision> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut g) = self.inner.lock() {
            g.conflicts.push(ConflictWaiter { prompt, tx });
        }
        rx
    }

    fn on_target_renamed(&mut self, local_path: PathBuf, remote_path: RemotePath) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.local_path = local_path;
                job.remote_path = remote_path;
                g.dirty = true;
            }
        }
    }

    fn on_progress(&mut self, delta: u64, offset: u64, total: u64) {
        if let Ok(mut g) = self.inner.lock() {
            let now = Instant::now();
            g.global_tracker.record(delta, now);
            if let Some(t) = g.trackers.get_mut(&self.id) {
                t.record(delta, now);
            }
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.transferred_bytes = offset;
                if total > 0 {
                    job.total_bytes = total;
                }
            }
        }
    }

    fn on_retry(&mut self, attempt: u32) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.attempts = attempt;
            }
        }
    }

    fn on_multipart_state(&mut self, state: Option<gravbay_core::MultipartResumeState>) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.multipart_resume = state;
                g.dirty = true;
            }
        }
    }
}

fn apply_outcome(inner: &Arc<Mutex<QueueInner>>, id: TransferId, outcome: WorkerOutcome) {
    if let Ok(mut g) = inner.lock() {
        g.signals.remove(&id);
        g.trackers.remove(&id);
        if let Some(job) = g.jobs.iter_mut().find(|j| j.id == id) {
            job.apply_outcome(outcome);
            g.dirty = true;
        }
    }
}
