//! Worker callback hooks mutating shared [`QueueInner`] state.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gravbay_core::{MultipartResumeState, RemoteFs, RemotePath};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::job::{ConflictDecision, PendingConflict, TransferId};
use crate::queue::{ConflictWaiter, QueueInner};
use crate::worker::WorkerHooks;

pub(super) struct QueueHooks {
    pub(super) id: TransferId,
    pub(super) inner: Arc<Mutex<QueueInner>>,
    pub(super) runtime: Handle,
}

impl WorkerHooks for QueueHooks {
    fn ask_conflict(&mut self, prompt: PendingConflict) -> oneshot::Receiver<ConflictDecision> {
        let (tx, rx) = oneshot::channel();
        if let Ok(mut g) = self.inner.lock() {
            g.conflicts.push(ConflictWaiter { prompt, tx });
            g.bump_rev();
        }
        rx
    }

    fn on_target_renamed(&mut self, local_path: PathBuf, remote_path: RemotePath) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.local_path = local_path;
                job.remote_path = remote_path;
                g.dirty = true;
                g.bump_rev();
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
            g.bump_rev();
        }
    }

    fn on_retry(&mut self, attempt: u32) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.attempts = attempt;
                g.bump_rev();
            }
        }
    }

    fn on_multipart_state(&mut self, state: Option<MultipartResumeState>) {
        if let Ok(mut g) = self.inner.lock() {
            if let Some(job) = g.jobs.iter_mut().find(|j| j.id == self.id) {
                job.multipart_resume = state;
                g.dirty = true;
                g.bump_rev();
            }
        }
    }

    fn request_reconnect(&mut self) -> Option<oneshot::Receiver<Option<Arc<dyn RemoteFs>>>> {
        let factory = self.inner.lock().ok()?.reconnect_factory.clone()?;
        let (tx, rx) = oneshot::channel();
        let inner = Arc::clone(&self.inner);
        self.runtime.spawn(async move {
            let fresh = factory().await;
            if let Some(ref fs) = fresh {
                if let Ok(mut g) = inner.lock() {
                    g.fs = Some(Arc::clone(fs));
                }
            }
            let _ = tx.send(fresh);
        });
        Some(rx)
    }
}
