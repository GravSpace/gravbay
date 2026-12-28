//! Secondary queue control operations kept outside `queue.rs` to stay under file-size limits.

use crate::job::TransferState;
use crate::queue::TransferQueue;

impl TransferQueue {
    /// Update the global transfer bandwidth cap in KiB/s (`None` or `Some(0)` = unlimited).
    pub fn set_bandwidth_limit_kbps(&self, limit_kbps: Option<u64>) {
        if let Ok(g) = self.inner.lock() {
            g.limiter.set_limit_kbps(limit_kbps);
        }
    }

    /// Return the active global bandwidth limit in KiB/s (`None` = unlimited).
    #[must_use]
    pub fn bandwidth_limit_kbps(&self) -> Option<u64> {
        self.inner.lock().ok().and_then(|g| g.limiter.limit_kbps())
    }

    /// Return whether unfinished queue state has unsaved changes.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.inner.lock().map(|g| g.dirty).unwrap_or(false)
    }

    /// Synchronously persist pending transfer jobs to disk (called on app exit).
    pub fn flush_state_now(&self) {
        let snapshot = self.inner.lock().ok().and_then(|mut g| {
            if !g.dirty {
                return None;
            }
            let path = g.state_path.clone()?;
            let jobs = g.jobs.clone();
            g.dirty = false;
            Some((path, jobs))
        });
        if let Some((path, jobs)) = snapshot {
            if crate::state_store::TransferStateStore::save_to(&path, &jobs).is_err() {
                if let Ok(mut g) = self.inner.lock() {
                    g.dirty = true;
                }
            }
        }
    }

    /// Re-queue every failed transfer job and return how many were retried.
    pub fn retry_failed(&self) -> usize {
        let mut retried = 0usize;
        if let Ok(mut g) = self.inner.lock() {
            for job in &mut g.jobs {
                if matches!(job.state, TransferState::Failed { .. }) {
                    job.state = TransferState::Queued;
                    job.attempts = 0;
                    retried += 1;
                }
            }
            if retried > 0 {
                g.dirty = true;
                g.bump_rev();
            }
        }
        if retried > 0 {
            self.wake.notify_one();
        }
        retried
    }
}
