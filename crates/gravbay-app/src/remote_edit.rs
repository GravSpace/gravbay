//! Remote file editing: download to temp dir, open in OS editor, watch saves, re-upload.
//!
//! `shortcut:` Uses the OS default editor and overwrites the remote file on save
//! without remote mtime conflict checks; upgrade when adding custom editor picker.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use gravbay_core::{CoreError, CoreResult, RemoteFs, RemotePath};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

const CHUNK_SIZE: usize = 256 * 1024;
const DEBOUNCE_WINDOW: Duration = Duration::from_millis(400);

/// Event emitted when a watched remote edit finishes uploading or fails.
#[derive(Debug, Clone)]
pub enum EditEvent {
    Saved { remote: RemotePath, bytes: u64 },
    Failed { remote: RemotePath, error: String },
}

/// Manages temporary edited files, OS watchers, and background re-uploads.
pub struct RemoteEditManager {
    session_root: PathBuf,
    next_slot: AtomicU64,
    watchers: Vec<RecommendedWatcher>,
    events: Arc<StdMutex<VecDeque<EditEvent>>>,
}

impl RemoteEditManager {
    /// Create a manager scoped to the current process ID under the OS temp dir.
    pub fn new() -> Self {
        let session_root =
            std::env::temp_dir().join(format!("gravbay-edit-{}", std::process::id()));
        Self {
            session_root,
            next_slot: AtomicU64::new(1),
            watchers: Vec::new(),
            events: Arc::new(StdMutex::new(VecDeque::new())),
        }
    }

    /// Drain pending upload status notifications for the UI poller.
    pub fn drain_events(&self) -> Vec<EditEvent> {
        self.events
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }

    /// Prepare a unique temp path, download `remote`, launch OS editor, and start watching.
    pub async fn open_and_watch(
        &mut self,
        fs: Arc<dyn RemoteFs>,
        remote: RemotePath,
        file_name: &str,
        rt: tokio::runtime::Handle,
    ) -> CoreResult<PathBuf> {
        let slot = self.next_slot.fetch_add(1, Ordering::Relaxed);
        let dir = self.session_root.join(slot.to_string());
        tokio::fs::create_dir_all(&dir).await?;
        let local_path = dir.join(sanitize_filename(file_name));

        let initial_bytes = download_all(fs.as_ref(), &remote).await?;
        let initial_hash = sha256_bytes(&initial_bytes);
        let mut file = tokio::fs::File::create(&local_path).await?;
        file.write_all(&initial_bytes).await?;
        file.flush().await?;
        drop(file);

        open::that_detached(&local_path).map_err(|err| {
            CoreError::Io(std::io::Error::other(format!(
                "failed to launch default editor: {err}"
            )))
        })?;

        let (tx, rx) = mpsc::unbounded_channel::<()>();
        let watched_name = local_path.file_name().map(std::ffi::OsStr::to_os_string);
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                if is_relevant_event(&event, watched_name.as_deref()) {
                    let _ = tx.send(());
                }
            }
        })
        .map_err(|err| {
            CoreError::Io(std::io::Error::other(format!(
                "failed to watch temp file: {err}"
            )))
        })?;

        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .map_err(|err| {
                CoreError::Io(std::io::Error::other(format!(
                    "failed to watch {}: {err}",
                    dir.display()
                )))
            })?;
        self.watchers.push(watcher);

        let events = Arc::clone(&self.events);
        let watch_path = local_path.clone();
        rt.spawn(watch_loop(rx, fs, remote, watch_path, initial_hash, events));

        Ok(local_path)
    }

    /// Remove temporary files created during this session.
    pub fn cleanup(&mut self) {
        self.watchers.clear();
        if self.session_root.exists() {
            let _ = std::fs::remove_dir_all(&self.session_root);
        }
    }
}

impl Default for RemoteEditManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RemoteEditManager {
    fn drop(&mut self) {
        self.cleanup();
    }
}

async fn watch_loop(
    mut rx: mpsc::UnboundedReceiver<()>,
    fs: Arc<dyn RemoteFs>,
    remote: RemotePath,
    local_path: PathBuf,
    mut last_hash: [u8; 32],
    events: Arc<StdMutex<VecDeque<EditEvent>>>,
) {
    while rx.recv().await.is_some() {
        // Coalesce bursty editor writes (atomic rename, flush, metadata update).
        tokio::time::sleep(DEBOUNCE_WINDOW).await;
        while rx.try_recv().is_ok() {}

        let bytes = match tokio::fs::read(&local_path).await {
            Ok(b) => b,
            Err(err) => {
                push_event(
                    &events,
                    EditEvent::Failed {
                        remote: remote.clone(),
                        error: err.to_string(),
                    },
                );
                continue;
            }
        };
        let hash = sha256_bytes(&bytes);
        if hash == last_hash {
            continue;
        }
        match upload_all(fs.as_ref(), &remote, &bytes).await {
            Ok(()) => {
                last_hash = hash;
                push_event(
                    &events,
                    EditEvent::Saved {
                        remote: remote.clone(),
                        bytes: bytes.len() as u64,
                    },
                );
            }
            Err(err) => {
                push_event(
                    &events,
                    EditEvent::Failed {
                        remote: remote.clone(),
                        error: err.to_string(),
                    },
                );
            }
        }
    }
}

pub(crate) async fn download_all(fs: &dyn RemoteFs, remote: &RemotePath) -> CoreResult<Vec<u8>> {
    download_all_limited(fs, remote, None).await
}

fn check_byte_limit(current: usize, added: usize, max_bytes: Option<u64>) -> CoreResult<()> {
    if let Some(limit) = max_bytes {
        if (current.saturating_add(added) as u64) > limit {
            return Err(CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("file exceeds preview limit ({limit} bytes)"),
            )));
        }
    }
    Ok(())
}

pub(crate) async fn download_all_limited(
    fs: &dyn RemoteFs,
    remote: &RemotePath,
    max_bytes: Option<u64>,
) -> CoreResult<Vec<u8>> {
    let mut out = Vec::new();
    if let Some(mut reader) = fs.open_read(remote, 0).await? {
        loop {
            let chunk = reader.read_next(CHUNK_SIZE).await?;
            if chunk.is_empty() {
                break;
            }
            check_byte_limit(out.len(), chunk.len(), max_bytes)?;
            out.extend_from_slice(&chunk);
        }
        return Ok(out);
    }

    let mut offset = 0_u64;
    loop {
        let chunk = fs.read_chunk(remote, offset, CHUNK_SIZE).await?;
        if chunk.is_empty() {
            break;
        }
        check_byte_limit(out.len(), chunk.len(), max_bytes)?;
        offset = offset.saturating_add(chunk.len() as u64);
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

pub(crate) async fn upload_all(
    fs: &dyn RemoteFs,
    remote: &RemotePath,
    bytes: &[u8],
) -> CoreResult<()> {
    if let Some(mut writer) = fs.open_write(remote, 0, true).await? {
        for chunk in bytes.chunks(CHUNK_SIZE) {
            if let Err(err) = writer.write_all(chunk).await {
                let _ = writer.abort().await;
                return Err(err);
            }
        }
        return writer.finish().await;
    }

    if bytes.is_empty() {
        return fs.write_chunk(remote, 0, &[]).await;
    }
    let mut offset = 0_u64;
    for chunk in bytes.chunks(CHUNK_SIZE) {
        fs.write_chunk(remote, offset, chunk).await?;
        offset = offset.saturating_add(chunk.len() as u64);
    }
    Ok(())
}

/// Stream a file directly from `src_fs` to `dst_fs` with a bounded 256 KB buffer.
pub(crate) async fn stream_copy(
    src_fs: &dyn RemoteFs,
    src: &RemotePath,
    dst_fs: &dyn RemoteFs,
    dst: &RemotePath,
) -> CoreResult<u64> {
    let mut reader = src_fs.open_read(src, 0).await?;
    let mut writer = dst_fs.open_write(dst, 0, true).await?;
    let mut read_offset = 0_u64;
    let mut write_offset = 0_u64;

    loop {
        let chunk = match reader.as_mut() {
            Some(r) => r.read_next(CHUNK_SIZE).await,
            None => src_fs.read_chunk(src, read_offset, CHUNK_SIZE).await,
        };
        let chunk = match chunk {
            Ok(c) => c,
            Err(err) => {
                if let Some(w) = writer.take() {
                    let _ = w.abort().await;
                }
                return Err(err);
            }
        };
        if chunk.is_empty() {
            break;
        }
        read_offset = read_offset.saturating_add(chunk.len() as u64);
        let res = match writer.as_mut() {
            Some(w) => w.write_all(&chunk).await,
            None => dst_fs.write_chunk(dst, write_offset, &chunk).await,
        };
        if let Err(err) = res {
            if let Some(w) = writer.take() {
                let _ = w.abort().await;
            }
            return Err(err);
        }
        write_offset = write_offset.saturating_add(chunk.len() as u64);
    }

    if let Some(w) = writer {
        w.finish().await?;
    } else if write_offset == 0 {
        dst_fs.write_chunk(dst, 0, &[]).await?;
    }
    Ok(write_offset)
}

fn is_relevant_event(event: &Event, target_name: Option<&std::ffi::OsStr>) -> bool {
    let relevant_kind = matches!(
        event.kind,
        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Any
    );
    if !relevant_kind {
        return false;
    }
    match target_name {
        Some(name) => event.paths.iter().any(|p| p.file_name() == Some(name)),
        None => true,
    }
}

fn push_event(events: &StdMutex<VecDeque<EditEvent>>, event: EditEvent) {
    if let Ok(mut guard) = events.lock() {
        guard.push_back(event);
    }
}

fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("remote-file");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == '\0' {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "remote-file".to_string()
    } else {
        cleaned
    }
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::{sanitize_filename, sha256_bytes, RemoteEditManager};

    #[test]
    fn sanitizes_remote_filename() {
        assert_eq!(sanitize_filename("../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(".."), "remote-file");
        assert_eq!(sanitize_filename("notes.md"), "notes.md");
    }

    #[test]
    fn sha256_detects_content_changes() {
        assert_eq!(sha256_bytes(b"hello"), sha256_bytes(b"hello"));
        assert_ne!(sha256_bytes(b"hello"), sha256_bytes(b"hello!"));
    }

    #[test]
    fn cleanup_removes_session_root() {
        let mut mgr = RemoteEditManager::new();
        let file = mgr.session_root.join("1/sample.txt");
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("create temp dir");
        }
        std::fs::write(&file, b"draft").expect("write temp file");
        assert!(mgr.session_root.exists());
        mgr.cleanup();
        assert!(!mgr.session_root.exists());
    }

    #[test]
    fn check_byte_limit_enforces_cap() {
        use super::check_byte_limit;

        assert!(check_byte_limit(10, 6, Some(16)).is_ok());
        assert!(check_byte_limit(10, 7, Some(16)).is_err());
        assert!(check_byte_limit(usize::MAX, 1, Some(16)).is_err());
        assert!(check_byte_limit(1024, 1024, None).is_ok());
    }
}
