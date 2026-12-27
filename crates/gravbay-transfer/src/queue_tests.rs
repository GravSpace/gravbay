//! Integration tests for `TransferQueue` using an in-memory mock `RemoteFs`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use gravbay_core::{
    ConflictRule, CoreError, CoreResult, EntryKind, FsCapabilities, Permissions, RemoteEntry,
    RemoteFs, RemotePath,
};

use crate::job::{ConflictAction, ConflictDecision, TransferState};
use crate::queue::TransferQueue;
use crate::retry::RetryPolicy;

#[derive(Default)]
struct MockState {
    files: HashMap<String, Vec<u8>>,
    fail_writes: usize,
    active_ops: usize,
    max_active: usize,
    write_delay: Option<Duration>,
}

struct MockFs {
    state: Arc<Mutex<MockState>>,
    read_calls: AtomicUsize,
}

impl MockFs {
    fn new(state: Arc<Mutex<MockState>>) -> Self {
        Self {
            state,
            read_calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl RemoteFs for MockFs {
    fn protocol_name(&self) -> &'static str {
        "MOCK"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: true,
            supports_rename: true,
            supports_write: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let prefix = if path.is_root() {
            "/".to_string()
        } else {
            format!("{}/", path.as_str())
        };
        let g = self.state.lock().expect("lock");
        let mut out = Vec::new();
        for (k, v) in &g.files {
            if let Some(name) = k.strip_prefix(&prefix) {
                if !name.contains('/') {
                    out.push(RemoteEntry {
                        path: RemotePath::parse(k).expect("path"),
                        name: name.to_string(),
                        kind: EntryKind::File,
                        size: Some(v.len() as u64),
                        modified: None,
                        permissions: None,
                        owner: None,
                    });
                }
            }
        }
        Ok(out)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let g = self.state.lock().expect("lock");
        let Some(data) = g.files.get(path.as_str()) else {
            return Err(CoreError::NotFound {
                path: path.to_string(),
            });
        };
        Ok(RemoteEntry {
            path: path.clone(),
            name: path.file_name().to_string(),
            kind: EntryKind::File,
            size: Some(data.len() as u64),
            modified: None,
            permissions: None,
            owner: None,
        })
    }

    async fn mkdir(&self, _: &RemotePath) -> CoreResult<()> {
        Ok(())
    }

    async fn rename(&self, _: &RemotePath, _: &RemotePath) -> CoreResult<()> {
        Ok(())
    }

    async fn remove(&self, _: &RemotePath, _: bool) -> CoreResult<()> {
        Ok(())
    }

    async fn chmod(&self, _: &RemotePath, _: Permissions) -> CoreResult<()> {
        Ok(())
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        self.read_calls.fetch_add(1, Ordering::SeqCst);
        let g = self.state.lock().expect("lock");
        let Some(data) = g.files.get(path.as_str()) else {
            return Err(CoreError::NotFound {
                path: path.to_string(),
            });
        };
        let start = (offset as usize).min(data.len());
        let end = start.saturating_add(len).min(data.len());
        Ok(data[start..end].to_vec())
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        let delay = {
            let mut g = self.state.lock().expect("lock");
            if g.fail_writes > 0 {
                g.fail_writes -= 1;
                return Err(CoreError::Connection {
                    message: "transient blip".into(),
                });
            }
            g.active_ops += 1;
            g.max_active = g.max_active.max(g.active_ops);
            g.write_delay
        };
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        let mut g = self.state.lock().expect("lock");
        g.active_ops = g.active_ops.saturating_sub(1);
        let buf = g.files.entry(path.to_string()).or_default();
        let off = offset as usize;
        if buf.len() < off {
            buf.resize(off, 0);
        }
        let end = off + data.len();
        if buf.len() < end {
            buf.resize(end, 0);
        }
        buf[off..end].copy_from_slice(data);
        Ok(())
    }

    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}

fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gravbay-qtest-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write");
    path
}

async fn wait_for(queue: &TransferQueue, predicate: impl Fn(&crate::queue::QueueSnapshot) -> bool) {
    for _ in 0..200 {
        if predicate(&queue.snapshot()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "timed out waiting for queue state: {:?}",
        queue.snapshot().summary
    );
}

#[tokio::test]
async fn enforces_concurrency_cap_and_retries_transient_error() {
    let state = Arc::new(Mutex::new(MockState {
        fail_writes: 1,
        write_delay: Some(Duration::from_millis(40)),
        ..MockState::default()
    }));
    let fs: Arc<dyn RemoteFs> = Arc::new(MockFs::new(Arc::clone(&state)));
    let retry = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(20),
    };
    let queue = TransferQueue::new(
        tokio::runtime::Handle::current(),
        2,
        ConflictRule::Overwrite,
        retry,
        None,
    );
    queue.set_session(Some("mock".into()), Some(fs));

    for i in 0..4 {
        let local = temp_file(&format!("up-{i}.bin"), b"hello gravbay");
        let remote = RemotePath::parse(&format!("/up-{i}.bin")).expect("path");
        queue.enqueue_upload(local, remote, 13);
    }

    wait_for(&queue, |s| {
        s.jobs.iter().all(|j| j.state == TransferState::Completed)
    })
    .await;
    let g = state.lock().expect("lock");
    assert!(
        g.max_active <= 2,
        "exceeded concurrency cap: {}",
        g.max_active
    );
    assert_eq!(g.files.len(), 4);
}

#[tokio::test]
async fn handles_skip_rename_and_ask_conflict_policies() {
    let state = Arc::new(Mutex::new(MockState::default()));
    state
        .lock()
        .expect("lock")
        .files
        .insert("/dup.txt".into(), b"old".to_vec());
    let fs: Arc<dyn RemoteFs> = Arc::new(MockFs::new(Arc::clone(&state)));

    let local = temp_file("dup.txt", b"new-content");
    let remote = RemotePath::parse("/dup.txt").expect("path");

    // Rename policy creates /dup (1).txt
    let q_ren = TransferQueue::new(
        tokio::runtime::Handle::current(),
        2,
        ConflictRule::Rename,
        RetryPolicy::default(),
        None,
    );
    q_ren.set_session(Some("m".into()), Some(Arc::clone(&fs)));
    q_ren.enqueue_upload(local.clone(), remote.clone(), 11);
    wait_for(&q_ren, |s| s.jobs[0].state == TransferState::Completed).await;
    assert!(state
        .lock()
        .expect("lock")
        .files
        .contains_key("/dup (1).txt"));

    // Ask policy surfaces PendingConflict until resolved with Skip
    let q_ask = TransferQueue::new(
        tokio::runtime::Handle::current(),
        2,
        ConflictRule::Ask,
        RetryPolicy::default(),
        None,
    );
    q_ask.set_session(Some("m".into()), Some(fs));
    let id = q_ask.enqueue_upload(local, remote, 11);
    wait_for(&q_ask, |s| s.pending_conflict.is_some()).await;
    q_ask.resolve_conflict(
        id,
        ConflictDecision {
            action: ConflictAction::Skip,
            apply_to_all: false,
        },
    );
    wait_for(&q_ask, |s| s.jobs[0].state == TransferState::Skipped).await;
}

#[tokio::test]
async fn resumes_download_from_nonzero_offset() {
    let state = Arc::new(Mutex::new(MockState::default()));
    let payload: Vec<u8> = b"0123456789abcdef".to_vec();
    state
        .lock()
        .expect("lock")
        .files
        .insert("/big.bin".into(), payload.clone());
    let fs: Arc<dyn RemoteFs> = Arc::new(MockFs::new(Arc::clone(&state)));

    let local = temp_file("partial.bin", &payload[..6]);
    let state_path = local.with_extension("toml");
    let job = crate::job::TransferJob {
        id: crate::job::TransferId(1),
        bookmark_id: Some("m".into()),
        direction: crate::job::Direction::Download,
        local_path: local.clone(),
        remote_path: RemotePath::parse("/big.bin").expect("path"),
        total_bytes: payload.len() as u64,
        transferred_bytes: 6,
        bytes_per_sec: 0,
        state: TransferState::Paused,
        attempts: 0,
        multipart_resume: None,
    };
    crate::state_store::TransferStateStore::save_to(&state_path, &[job]).expect("save");

    let queue = TransferQueue::new(
        tokio::runtime::Handle::current(),
        1,
        ConflictRule::Ask,
        RetryPolicy::default(),
        Some(state_path.clone()),
    );
    queue.set_session(Some("m".into()), Some(fs));
    queue.resume(crate::job::TransferId(1));

    wait_for(&queue, |s| s.jobs[0].state == TransferState::Completed).await;
    assert_eq!(std::fs::read(&local).expect("read"), payload);
    let _ = std::fs::remove_file(&state_path);
}

#[tokio::test]
async fn snapshot_if_changed_skips_idle_clones() {
    let queue = TransferQueue::new(
        tokio::runtime::Handle::current(),
        1,
        ConflictRule::Ask,
        RetryPolicy::default(),
        None,
    );
    let (rev0, snap0) = queue.snapshot_if_changed(u64::MAX).expect("initial snap");
    assert!(snap0.jobs.is_empty());
    assert!(queue.snapshot_if_changed(rev0).is_none());

    let local = temp_file("rev.bin", b"abc");
    let remote = RemotePath::parse("/rev.bin").expect("path");
    let _id = queue.enqueue_upload(local, remote, 3);
    let (rev1, snap1) = queue.snapshot_if_changed(rev0).expect("updated snap");
    assert_ne!(rev1, rev0);
    assert_eq!(snap1.jobs.len(), 1);
}

#[tokio::test]
async fn reconnect_factory_swaps_dropped_session_and_completes() {
    let broken_state = Arc::new(Mutex::new(MockState {
        fail_writes: 10,
        ..MockState::default()
    }));
    let healthy_state = Arc::new(Mutex::new(MockState::default()));
    let broken = Arc::new(MockFs::new(broken_state));
    let healthy = Arc::new(MockFs::new(Arc::clone(&healthy_state)));
    let healthy_clone = Arc::clone(&healthy);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_c = Arc::clone(&calls);

    let local = temp_file("reconn.bin", b"hello-reconnect");
    let remote = RemotePath::parse("/reconn.bin").expect("path");
    let queue = TransferQueue::new(
        tokio::runtime::Handle::current(),
        1,
        ConflictRule::Overwrite,
        RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(20),
        },
        None,
    );
    queue.set_session(Some("m".into()), Some(broken));
    queue.set_reconnect_factory(Some(Arc::new(move || {
        calls_c.fetch_add(1, Ordering::SeqCst);
        let h = Arc::clone(&healthy_clone);
        Box::pin(async move { Some(h as Arc<dyn RemoteFs>) })
    })));
    queue.enqueue_upload(local, remote.clone(), 15);

    wait_for(&queue, |s| s.jobs[0].state == TransferState::Completed).await;
    assert!(calls.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        healthy_state
            .lock()
            .expect("lock")
            .files
            .get(remote.as_str()),
        Some(&b"hello-reconnect".to_vec())
    );
}

#[tokio::test]
async fn clear_failed_and_remove_job_drop_failed_only() {
    let broken_state = Arc::new(Mutex::new(MockState {
        fail_writes: 10,
        ..MockState::default()
    }));
    let broken = Arc::new(MockFs::new(broken_state));
    let queue = TransferQueue::new(
        tokio::runtime::Handle::current(),
        1,
        ConflictRule::Overwrite,
        RetryPolicy {
            max_attempts: 1,
            base_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(5),
        },
        None,
    );
    queue.set_session(Some("m".into()), Some(broken));
    let id1 = queue.enqueue_upload(
        temp_file("fail1.bin", b"a"),
        RemotePath::parse("/fail1.bin").expect("path"),
        1,
    );
    let id2 = queue.enqueue_upload(
        temp_file("fail2.bin", b"b"),
        RemotePath::parse("/fail2.bin").expect("path"),
        1,
    );
    wait_for(&queue, |s| {
        s.jobs.len() == 2
            && s.jobs
                .iter()
                .all(|j| matches!(j.state, TransferState::Failed { .. }))
    })
    .await;

    queue.remove_job(id1);
    let after_one = queue.snapshot();
    assert_eq!(after_one.jobs.len(), 1);
    assert_eq!(after_one.jobs[0].id, id2);

    queue.clear_failed();
    assert!(queue.snapshot().jobs.is_empty());
}
