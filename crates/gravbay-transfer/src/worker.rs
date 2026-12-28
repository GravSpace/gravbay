//! Single-job streaming transfer worker with resume, conflict policy, and retry backoff.

use std::collections::HashSet;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gravbay_core::{
    ConflictRule, CoreError, CoreResult, MultipartResumeState, RemoteFs, RemotePath,
};
use tokio::fs::{self, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::oneshot;

use crate::bandwidth::BandwidthLimiter;
use crate::conflict::unique_renamed_path;
use crate::job::{ConflictAction, ConflictDecision, Direction, PendingConflict, TransferJob};
use crate::retry::RetryPolicy;

/// Streaming chunk size (256 KiB).
pub const CHUNK_SIZE: usize = 256 * 1024;

/// Maximum automatic session reconnect attempts per transfer job on transient drops.
const MAX_RECONNECT_ATTEMPTS: u32 = 3;

/// Shared pause/cancel flags checked between chunks and backoff slices.
#[derive(Debug, Default)]
pub struct ControlSignal {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

impl ControlSignal {
    /// Request pausing the job while retaining its byte offset.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    /// Clear pause flag before resuming.
    pub fn clear_pause(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    /// Request cancelling the job.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Returns `true` when paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Returns `true` when cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Terminal outcome returned by [`run_job`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerOutcome {
    /// Transfer finished completely.
    Completed,
    /// Transfer skipped due to conflict policy.
    Skipped,
    /// Transfer paused cleanly at `offset`.
    Paused(u64),
    /// Transfer cancelled by user.
    Cancelled,
    /// Transfer stopped after error (non-transient or retries exhausted).
    Failed {
        /// Safe error message for the user.
        reason: String,
        /// Offset reached before stopping.
        offset: u64,
    },
}

/// Callback hooks invoked by [`run_job`] to update queue state.
pub trait WorkerHooks: Send {
    /// Ask the UI to resolve a filename conflict and await the user's choice.
    fn ask_conflict(&mut self, conflict: PendingConflict) -> oneshot::Receiver<ConflictDecision>;

    /// Persist a renamed destination path when conflict resolution picks `Rename`.
    fn on_target_renamed(&mut self, local_path: PathBuf, remote_path: RemotePath);

    /// Report newly transferred bytes (`delta`), current `offset`, and `total`.
    fn on_progress(&mut self, delta: u64, offset: u64, total: u64);

    /// Record a retry attempt about to start.
    fn on_retry(&mut self, attempt: u32);

    /// Persist or clear S3 multipart resume metadata for the current upload job.
    fn on_multipart_state(&mut self, _state: Option<MultipartResumeState>) {}

    /// Request a fresh [`RemoteFs`] session after a transient disconnect.
    ///
    /// Returns `None` when no reconnect factory is configured.
    fn request_reconnect(&mut self) -> Option<oneshot::Receiver<Option<Arc<dyn RemoteFs>>>> {
        None
    }
}

/// Resolved destination target plus whether existing content should be truncated.
struct ResolvedTarget {
    local_path: PathBuf,
    remote_path: RemotePath,
    truncate: bool,
}

/// Execute one transfer job with conflict resolution, streaming I/O, and retries.
pub async fn run_job(
    fs: Arc<dyn RemoteFs>,
    job: TransferJob,
    conflict_rule: ConflictRule,
    retry: RetryPolicy,
    signal: Arc<ControlSignal>,
    limiter: &BandwidthLimiter,
    hooks: &mut dyn WorkerHooks,
) -> WorkerOutcome {
    let mut offset = job.transferred_bytes;
    let mut local_path = job.local_path.clone();
    let mut remote_path = job.remote_path.clone();
    let mut truncate = offset == 0;

    if offset == 0 {
        match resolve_conflict(&*fs, &job, conflict_rule, hooks).await {
            Ok(Some(target)) => {
                if target.local_path != local_path || target.remote_path != remote_path {
                    hooks.on_target_renamed(target.local_path.clone(), target.remote_path.clone());
                }
                local_path = target.local_path;
                remote_path = target.remote_path;
                truncate = target.truncate;
            }
            Ok(None) if signal.is_cancelled() => return WorkerOutcome::Cancelled,
            Ok(None) => return WorkerOutcome::Skipped,
            Err(err) => {
                return WorkerOutcome::Failed {
                    reason: err.to_string(),
                    offset,
                }
            }
        }
    }

    let mut fs = fs;
    let mut attempt: u32 = job.attempts;
    let mut reconnects: u32 = 0;
    let mut resume_state = job.multipart_resume.clone();
    if let Some(st) = &resume_state {
        offset = st.completed_bytes();
    }
    loop {
        if let Some(stopped) = check_stop(&signal, offset) {
            return stopped;
        }
        let offset_before = offset;
        let step = match job.direction {
            Direction::Upload => {
                let mut ctx = UploadCtx {
                    local_path: &local_path,
                    remote_path: &remote_path,
                    offset: &mut offset,
                    truncate,
                    resume_state: &mut resume_state,
                };
                transfer_upload(&*fs, &mut ctx, &signal, limiter, hooks).await
            }
            Direction::Download => {
                let mut ctx = DownloadCtx {
                    local_path: &local_path,
                    remote_path: &remote_path,
                    offset: &mut offset,
                    truncate,
                };
                transfer_download(&*fs, &mut ctx, &signal, limiter, hooks).await
            }
        };
        truncate = false; // Any retry after partial progress resumes from `offset`.
        match step {
            Ok(Some(stopped)) => return stopped,
            Ok(None) => return WorkerOutcome::Completed,
            Err(err) => {
                if offset >= offset_before.saturating_add(CHUNK_SIZE as u64) {
                    attempt = 0;
                    reconnects = 0;
                }
                attempt = attempt.saturating_add(1);
                let Some(delay) = retry.next_delay(attempt).filter(|_| err.is_transient()) else {
                    return WorkerOutcome::Failed {
                        reason: err.to_string(),
                        offset,
                    };
                };
                hooks.on_retry(attempt);
                if let Some(stopped) = sleep_interruptible(delay, &signal, offset).await {
                    return stopped;
                }
                if reconnects < MAX_RECONNECT_ATTEMPTS {
                    if let Some(rx) = hooks.request_reconnect() {
                        reconnects = reconnects.saturating_add(1);
                        if let Ok(Some(fresh)) = rx.await {
                            fs = fresh;
                        }
                    }
                }
            }
        }
    }
}

async fn resolve_conflict(
    fs: &dyn RemoteFs,
    job: &TransferJob,
    rule: ConflictRule,
    hooks: &mut dyn WorkerHooks,
) -> CoreResult<Option<ResolvedTarget>> {
    let existing_size = match job.direction {
        Direction::Upload => match fs.stat(&job.remote_path).await {
            Ok(entry) => entry.size,
            Err(CoreError::NotFound { .. }) => return Ok(Some(default_target(job, false))),
            Err(err) => return Err(err),
        },
        Direction::Download => match fs::metadata(&job.local_path).await {
            Ok(meta) => Some(meta.len()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Some(default_target(job, false)));
            }
            Err(err) => return Err(err.into()),
        },
    };

    let action = match rule {
        ConflictRule::Overwrite => ConflictAction::Overwrite,
        ConflictRule::Skip => ConflictAction::Skip,
        ConflictRule::Rename => ConflictAction::Rename,
        ConflictRule::Ask => {
            let prompt = PendingConflict {
                job_id: job.id,
                direction: job.direction,
                file_name: job.file_name(),
                source_size: job.total_bytes,
                existing_size,
            };
            hooks
                .ask_conflict(prompt)
                .await
                .map(|d| d.action)
                .unwrap_or(ConflictAction::Cancel)
        }
    };

    match action {
        ConflictAction::Overwrite => Ok(Some(default_target(job, true))),
        ConflictAction::Skip | ConflictAction::Cancel => Ok(None),
        ConflictAction::Rename => Ok(Some(rename_target(fs, job).await?)),
    }
}

fn default_target(job: &TransferJob, truncate: bool) -> ResolvedTarget {
    ResolvedTarget {
        local_path: job.local_path.clone(),
        remote_path: job.remote_path.clone(),
        truncate,
    }
}

async fn rename_target(fs: &dyn RemoteFs, job: &TransferJob) -> CoreResult<ResolvedTarget> {
    let mut local_path = job.local_path.clone();
    let mut remote_path = job.remote_path.clone();
    match job.direction {
        Direction::Upload => {
            let parent = remote_path.parent().unwrap_or_else(RemotePath::root);
            let existing: HashSet<String> = fs
                .list(&parent)
                .await?
                .into_iter()
                .map(|e| e.name)
                .collect();
            let new_name = unique_renamed_path(remote_path.file_name(), &existing);
            remote_path = parent.join(&new_name)?;
        }
        Direction::Download => {
            let parent = local_path.parent().unwrap_or_else(|| Path::new("."));
            let mut existing = HashSet::new();
            if let Ok(mut rd) = fs::read_dir(parent).await {
                while let Ok(Some(entry)) = rd.next_entry().await {
                    existing.insert(entry.file_name().to_string_lossy().into_owned());
                }
            }
            let file_name = local_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| remote_path.file_name().to_string());
            local_path = parent.join(unique_renamed_path(&file_name, &existing));
        }
    }
    Ok(ResolvedTarget {
        local_path,
        remote_path,
        truncate: true,
    })
}

struct UploadCtx<'a> {
    local_path: &'a Path,
    remote_path: &'a RemotePath,
    offset: &'a mut u64,
    truncate: bool,
    resume_state: &'a mut Option<MultipartResumeState>,
}

async fn transfer_upload(
    fs: &dyn RemoteFs,
    ctx: &mut UploadCtx<'_>,
    signal: &ControlSignal,
    limiter: &BandwidthLimiter,
    hooks: &mut dyn WorkerHooks,
) -> CoreResult<Option<WorkerOutcome>> {
    let mut file = fs::File::open(ctx.local_path).await?;
    let total = file.metadata().await?.len();
    if *ctx.offset > 0 {
        file.seek(SeekFrom::Start(*ctx.offset)).await?;
    }
    let mut writer = fs
        .open_write_sized(
            ctx.remote_path,
            *ctx.offset,
            ctx.truncate,
            ctx.resume_state.as_ref(),
            Some(total),
        )
        .await?;
    if total == 0 {
        match writer.take() {
            Some(w) => w.finish().await?,
            None => fs.write_chunk(ctx.remote_path, 0, &[]).await?,
        }
        hooks.on_multipart_state(None);
        return Ok(None);
    }
    let mut buf = vec![0_u8; CHUNK_SIZE];
    loop {
        if let Some(stopped) = check_stop(signal, *ctx.offset) {
            if let Some(w) = writer {
                if matches!(stopped, WorkerOutcome::Paused(_)) {
                    let saved = w.suspend().await;
                    if let Some(st) = &saved {
                        *ctx.offset = st.completed_bytes();
                    }
                    *ctx.resume_state = saved.clone();
                    hooks.on_multipart_state(saved);
                    return Ok(Some(WorkerOutcome::Paused(*ctx.offset)));
                }
                let _ = w.abort().await;
            }
            *ctx.resume_state = None;
            hooks.on_multipart_state(None);
            return Ok(Some(stopped));
        }
        let read = file.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        limiter.acquire(read).await;
        let write_res = match writer.as_mut() {
            Some(w) => w.write_all(&buf[..read]).await,
            None => {
                fs.write_chunk(ctx.remote_path, *ctx.offset, &buf[..read])
                    .await
            }
        };
        if let Err(err) = write_res {
            if let Some(w) = writer {
                let saved = w.resume_state();
                if let Some(st) = &saved {
                    *ctx.offset = st.completed_bytes();
                    *ctx.resume_state = saved.clone();
                    hooks.on_multipart_state(saved);
                } else {
                    let _ = w.abort().await;
                    *ctx.resume_state = None;
                    hooks.on_multipart_state(None);
                }
            }
            return Err(err);
        }
        *ctx.offset = ctx.offset.saturating_add(read as u64);
        hooks.on_progress(read as u64, *ctx.offset, total);
    }
    if let Some(w) = writer {
        w.finish().await?;
    }
    *ctx.resume_state = None;
    hooks.on_multipart_state(None);
    Ok(None)
}

struct DownloadCtx<'a> {
    local_path: &'a Path,
    remote_path: &'a RemotePath,
    offset: &'a mut u64,
    truncate: bool,
}

async fn transfer_download(
    fs: &dyn RemoteFs,
    ctx: &mut DownloadCtx<'_>,
    signal: &ControlSignal,
    limiter: &BandwidthLimiter,
    hooks: &mut dyn WorkerHooks,
) -> CoreResult<Option<WorkerOutcome>> {
    if let Some(parent) = ctx.local_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).await?;
        }
    }
    let total = fs.stat(ctx.remote_path).await?.size.unwrap_or(0);
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(ctx.truncate && *ctx.offset == 0)
        .open(ctx.local_path)
        .await?;
    if *ctx.offset > 0 {
        file.seek(SeekFrom::Start(*ctx.offset)).await?;
    }
    let mut reader = fs.open_read(ctx.remote_path, *ctx.offset).await?;
    loop {
        if let Some(stopped) = check_stop(signal, *ctx.offset) {
            let _ = file.flush().await;
            return Ok(Some(stopped));
        }
        let chunk = match reader.as_mut() {
            Some(r) => r.read_next(CHUNK_SIZE).await?,
            None => fs.read_chunk(ctx.remote_path, *ctx.offset, CHUNK_SIZE).await?,
        };
        if chunk.is_empty() {
            break;
        }
        file.write_all(&chunk).await?;
        let n = chunk.len() as u64;
        limiter.acquire(chunk.len()).await;
        *ctx.offset = ctx.offset.saturating_add(n);
        hooks.on_progress(n, *ctx.offset, total.max(*ctx.offset));
    }
    file.flush().await?;
    Ok(None)
}

fn check_stop(signal: &ControlSignal, offset: u64) -> Option<WorkerOutcome> {
    if signal.is_cancelled() {
        Some(WorkerOutcome::Cancelled)
    } else if signal.is_paused() {
        Some(WorkerOutcome::Paused(offset))
    } else {
        None
    }
}

async fn sleep_interruptible(
    delay: Duration,
    signal: &ControlSignal,
    offset: u64,
) -> Option<WorkerOutcome> {
    let mut remaining = delay;
    while !remaining.is_zero() {
        if let Some(stopped) = check_stop(signal, offset) {
            return Some(stopped);
        }
        let step = remaining.min(Duration::from_millis(50));
        tokio::time::sleep(step).await;
        remaining = remaining.saturating_sub(step);
    }
    None
}
