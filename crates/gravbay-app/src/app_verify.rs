//! Automatic post-transfer SHA-256 verification (`V4`, capped at 500 MiB).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::{RemoteFs, RemotePath};
use gravbay_transfer::{Direction, QueueSnapshot, TransferId, TransferJob, TransferState};

use crate::app::GravbayApp;
use crate::app_info_modal::{local_sha256, stream_sha256};
use crate::state::Toast;

/// Upper size cap for automatic post-transfer SHA-256 verification (matches Settings UI).
pub(crate) const AUTO_VERIFY_MAX_BYTES: u64 = 500 * 1024 * 1024;

type TransferOriginKey = (u8, RemotePath, PathBuf);

fn direction_tag(dir: Direction) -> u8 {
    match dir {
        Direction::Upload => 0,
        Direction::Download => 1,
    }
}

/// Tracks completed job IDs and originating session handles across tab switches and restarts.
///
/// Note: Origins are queued FIFO per `(direction, remote, local)` without changing `queue.rs`
/// (already 499 lines), so two identical concurrent transfers finishing out of order may swap handles.
pub(crate) struct VerifyTracker<S = Arc<dyn RemoteFs>> {
    seeded: bool,
    verified_ids: HashSet<TransferId>,
    origins: HashMap<TransferOriginKey, VecDeque<S>>,
}

impl<S> Default for VerifyTracker<S> {
    fn default() -> Self {
        Self {
            seeded: false,
            verified_ids: HashSet::new(),
            origins: HashMap::new(),
        }
    }
}

impl<S> VerifyTracker<S> {
    /// Record the `RemoteFs` session that queued a transfer so verification stays pinned to it.
    pub(crate) fn record_origin(
        &mut self,
        direction: Direction,
        remote: RemotePath,
        local: PathBuf,
        fs: S,
    ) {
        self.origins
            .entry((direction_tag(direction), remote, local))
            .or_default()
            .push_back(fs);
    }

    fn seed_existing(&mut self, jobs: &[TransferJob]) {
        for j in jobs {
            if j.state == TransferState::Completed {
                self.verified_ids.insert(j.id);
            }
        }
        self.seeded = true;
    }

    fn take_origin(&mut self, job: &TransferJob) -> Option<S> {
        let key = (
            direction_tag(job.direction),
            job.remote_path.clone(),
            job.local_path.clone(),
        );
        let queue = self.origins.get_mut(&key)?;
        let origin = queue.pop_front();
        if queue.is_empty() {
            self.origins.remove(&key);
        }
        origin
    }
}

/// Decide whether a completed transfer should trigger automatic streaming SHA-256 verification.
pub(crate) fn should_auto_verify(enabled: bool, size: u64) -> bool {
    enabled && size > 0 && size <= AUTO_VERIFY_MAX_BYTES
}

/// Select newly completed eligible jobs and resolve their originating session handle.
fn take_verify_targets<S: Clone>(
    tracker: &mut VerifyTracker<S>,
    jobs: &[TransferJob],
    enabled: bool,
    open_tabs: &[(String, S)],
) -> Vec<(S, String, RemotePath, PathBuf)> {
    if !tracker.seeded {
        tracker.seed_existing(jobs);
        return Vec::new();
    }
    if jobs.is_empty() {
        tracker.verified_ids.clear();
        tracker.origins.clear();
        return Vec::new();
    }
    let mut out = Vec::new();
    for j in jobs {
        if j.state != TransferState::Completed {
            if matches!(j.state, TransferState::Failed { .. } | TransferState::Cancelled) {
                let _ = tracker.take_origin(j);
            }
            continue;
        }
        if !tracker.verified_ids.insert(j.id) {
            continue;
        }
        let origin = tracker.take_origin(j);
        if !should_auto_verify(enabled, j.total_bytes) {
            continue;
        }
        let resolved_fs = origin.or_else(|| {
            let bm_id = j.bookmark_id.as_deref()?;
            open_tabs
                .iter()
                .find(|(id, _)| id == bm_id)
                .map(|(_, fs)| fs.clone())
        });
        let Some(fs) = resolved_fs else {
            continue;
        };
        let name = j.remote_path.file_name().to_string();
        out.push((fs, name, j.remote_path.clone(), j.local_path.clone()));
    }
    out
}

/// Inspect a queue snapshot and spawn streaming verification for newly completed eligible jobs.
pub(crate) fn check_and_spawn_verify(
    app: &mut GravbayApp,
    snap: &QueueSnapshot,
    cx: &mut Context<GravbayApp>,
) {
    let enabled = app.bookmarks.config.verify_sha256;
    let open_tabs: Vec<(String, Arc<dyn RemoteFs>)> = app
        .tabs
        .tabs()
        .iter()
        .filter_map(|t| {
            let id = t.bookmark.as_ref()?.id.clone();
            let fs = t.fs.clone()?;
            Some((id, fs))
        })
        .collect();
    let to_verify = {
        let Ok(mut tracker) = app.verify_tracker.lock() else {
            return;
        };
        take_verify_targets(&mut tracker, &snap.jobs, enabled, &open_tabs)
    };
    for (fs, name, remote, local) in to_verify {
        spawn_verify_pair(app, fs, name, remote, local, cx);
    }
}

fn spawn_verify_pair(
    app: &GravbayApp,
    fs: Arc<dyn RemoteFs>,
    name: String,
    remote: RemotePath,
    local: PathBuf,
    cx: &mut Context<GravbayApp>,
) {
    let rt = app.runtime.handle().clone();
    cx.spawn(async move |this, cx| {
        if !local.is_file() {
            return;
        }
        let remote_res = rt
            .spawn(async move { stream_sha256(fs, &remote).await })
            .await;
        let local_res = rt.spawn_blocking(move || local_sha256(&local)).await;
        let _ = this.update(cx, |app, cx| {
            match (remote_res, local_res) {
                (Ok(Ok(r_hex)), Ok(Ok(l_hex))) if r_hex.eq_ignore_ascii_case(&l_hex) => {
                    app.show_toast(Toast::success(format!("SHA-256 verified: {name}")));
                }
                (Ok(Ok(_)), Ok(Ok(_))) => {
                    app.show_toast(Toast::error(format!("SHA-256 MISMATCH: {name}")));
                }
                _ => {
                    app.show_toast(Toast::info(format!("SHA-256 check skipped for {name}")));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completed_job(id: u64, path: &str, bm: Option<&str>) -> TransferJob {
        TransferJob {
            id: TransferId(id),
            bookmark_id: bm.map(str::to_string),
            direction: Direction::Download,
            local_path: PathBuf::from(format!("/tmp/{id}.bin")),
            remote_path: RemotePath::parse(path).expect("path"),
            total_bytes: 1024,
            transferred_bytes: 1024,
            bytes_per_sec: 0,
            state: TransferState::Completed,
            attempts: 1,
            multipart_resume: None,
        }
    }

    #[test]
    fn enforces_auto_verify_size_cap() {
        assert!(!should_auto_verify(false, 1024));
        assert!(!should_auto_verify(true, 0));
        assert!(should_auto_verify(true, 1024));
        assert!(should_auto_verify(true, AUTO_VERIFY_MAX_BYTES));
        assert!(!should_auto_verify(true, AUTO_VERIFY_MAX_BYTES + 1));
    }

    #[test]
    fn seeds_existing_completed_jobs_and_pins_origin_session() {
        let mut tracker = VerifyTracker::<&'static str>::default();
        let old = completed_job(1, "/old.bin", Some("bm-a"));
        assert!(take_verify_targets(&mut tracker, std::slice::from_ref(&old), true, &[]).is_empty());

        let fresh = completed_job(2, "/fresh.bin", Some("bm-b"));
        tracker.record_origin(
            fresh.direction,
            fresh.remote_path.clone(),
            fresh.local_path.clone(),
            "ORIGIN",
        );
        let hits = take_verify_targets(
            &mut tracker,
            &[old, fresh],
            true,
            &[("bm-b".to_string(), "OTHER")],
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "ORIGIN");
    }

    #[test]
    fn skips_completed_job_when_no_origin_or_matching_bookmark() {
        let mut tracker = VerifyTracker::<&'static str>::default();
        assert!(take_verify_targets(&mut tracker, &[], true, &[]).is_empty());
        let orphan = completed_job(9, "/orphan.bin", Some("closed-bm"));
        let hits = take_verify_targets(
            &mut tracker,
            &[orphan],
            true,
            &[("active-bm".to_string(), "OTHER")],
        );
        assert!(hits.is_empty());
    }

    #[test]
    fn preserves_fifo_origins_for_identical_concurrent_transfers() {
        let mut tracker = VerifyTracker::<&'static str>::default();
        assert!(take_verify_targets(&mut tracker, &[], true, &[]).is_empty());
        let mut a = completed_job(10, "/dup.bin", Some("bm-1"));
        let mut b = completed_job(11, "/dup.bin", Some("bm-2"));
        a.local_path = PathBuf::from("/tmp/dup.bin");
        b.local_path = PathBuf::from("/tmp/dup.bin");
        tracker.record_origin(a.direction, a.remote_path.clone(), a.local_path.clone(), "FIRST");
        tracker.record_origin(b.direction, b.remote_path.clone(), b.local_path.clone(), "SECOND");
        let hits = take_verify_targets(&mut tracker, &[a, b], true, &[]);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].0, "FIRST");
        assert_eq!(hits[1].0, "SECOND");
        assert!(tracker.origins.is_empty());
    }
}
