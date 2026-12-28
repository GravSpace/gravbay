//! Transfer queue polling, native file pickers, drag-and-drop, and conflict dispatch.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, ExternalPaths, PathPromptOptions};
use gravbay_core::{RemoteFs, RemotePath};
use gravbay_transfer::{ConflictAction, ConflictDecision, Direction, TransferId, TransferState};

use crate::app::GravbayApp;
use crate::app_ops::spawn_list_dir;
use crate::state::{ActiveModal, Toast};

const ACTIVE_POLL_INTERVAL: Duration = Duration::from_millis(200);
const SESSION_POLL_INTERVAL: Duration = Duration::from_millis(3000);
const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(2000);

static SESSION_MONITOR_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn set_session_monitor_active(active: bool) {
    SESSION_MONITOR_ACTIVE.store(active, std::sync::atomic::Ordering::Relaxed);
}

/// One resolved upload item paired with any directories that should exist first.
struct UploadItem {
    local: PathBuf,
    remote: RemotePath,
    size: u64,
}

pub(crate) fn start_transfer_poller(app: &GravbayApp, cx: &mut Context<GravbayApp>) {
    let rt = app.runtime.handle().clone();
    let queue = app.transfer_queue.clone();
    let (tx, mut rx) =
        tokio::sync::mpsc::channel::<Option<(u64, gravbay_transfer::QueueSnapshot)>>(1);
    let active_flag = Arc::new(std::sync::atomic::AtomicBool::new(
        app.transfer_snapshot.summary.active_count > 0
            || app.transfer_snapshot.summary.queued_count > 0,
    ));
    let active_bg = Arc::clone(&active_flag);
    let queue_bg = queue.clone();
    let rt_bg = rt.clone();
    rt.spawn(async move {
        let mut last_rev: u64 = u64::MAX;
        let mut persist_tick: u32 = 0;
        let mut session_elapsed = Duration::ZERO;
        loop {
            let busy = active_bg.load(std::sync::atomic::Ordering::Relaxed);
            let watching = SESSION_MONITOR_ACTIVE.load(std::sync::atomic::Ordering::Relaxed);
            let interval = if busy {
                ACTIVE_POLL_INTERVAL
            } else if watching {
                SESSION_POLL_INTERVAL
            } else {
                IDLE_POLL_INTERVAL
            };
            tokio::time::sleep(interval).await;
            persist_tick = persist_tick.wrapping_add(1);
            if (busy || persist_tick.is_multiple_of(5)) && queue_bg.is_dirty() {
                let q = queue_bg.clone();
                let _ = rt_bg.spawn_blocking(move || q.persist_if_dirty()).await;
            }
            let next = queue_bg.snapshot_if_changed(last_rev);
            if let Some((rev, _)) = &next {
                last_rev = *rev;
            }
            session_elapsed = session_elapsed.saturating_add(interval);
            let should_check_sessions = watching && session_elapsed >= SESSION_POLL_INTERVAL;
            if next.is_some() || should_check_sessions {
                session_elapsed = Duration::ZERO;
                if tx.send(next).await.is_err() {
                    break;
                }
            }
        }
    });
    cx.spawn(async move |this, cx| {
        let mut last_completed_uploads: usize = 0;
        let mut was_busy = false;
        while let Some(maybe_snap) = rx.recv().await {
            let updated = this.update(cx, |app, cx| {
                let mut changed = false;
                if let Some((_, snap)) = maybe_snap {
                    let is_busy = snap.summary.active_count > 0 || snap.summary.queued_count > 0;
                    if was_busy && !is_busy && app.bookmarks.config.notify_on_complete {
                        let failed = snap
                            .jobs
                            .iter()
                            .filter(|j| matches!(j.state, TransferState::Failed { .. }))
                            .count();
                        let done = snap
                            .jobs
                            .iter()
                            .filter(|j| j.state == TransferState::Completed)
                            .count();
                        let body = if failed > 0 {
                            format!("{done} completed, {failed} failed")
                        } else {
                            format!("{done} transfer(s) finished")
                        };
                        crate::notify_os::send_os_notification("Gravbay transfers", &body);
                    }
                    was_busy = is_busy;
                    active_flag.store(is_busy, std::sync::atomic::Ordering::Relaxed);
                    let completed_uploads = snap
                        .jobs
                        .iter()
                        .filter(|j| {
                            j.direction == Direction::Upload && j.state == TransferState::Completed
                        })
                        .count();
                    let pending_conflict = snap.pending_conflict.clone();
                    crate::app_verify::check_and_spawn_verify(app, &snap, cx);
                    app.transfer_snapshot = snap;
                    changed = true;

                    if let Some(conflict) = pending_conflict {
                        if app.modal.is_none() {
                            app.conflict_apply_all = false;
                            app.modal = Some(ActiveModal::Conflict(conflict));
                        }
                    }
                    if completed_uploads > last_completed_uploads && app.tabs.active().fs.is_some()
                    {
                        last_completed_uploads = completed_uploads;
                        let path = app.tabs.active().browser.current_path.clone();
                        spawn_list_dir(app, path, false, cx);
                    } else if completed_uploads < last_completed_uploads {
                        last_completed_uploads = completed_uploads;
                    }
                }
                let edit_changed = app.drain_edit_events();
                let conn_changed = app.tabs.sync_disconnected_states();
                let has_sessions = app.tabs.tabs().iter().any(|t| t.fs.is_some());
                set_session_monitor_active(has_sessions);
                if changed || edit_changed || conn_changed {
                    cx.notify();
                }
            });
            if updated.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl GravbayApp {
    pub(crate) fn prompt_upload_files(&mut self, cx: &mut Context<Self>) {
        if self.tabs.active().fs.is_none() {
            self.show_toast(Toast::info("Connect to a bookmark before uploading"));
            cx.notify();
            return;
        }
        if !self.guard_tab_writable(self.tabs.active_id(), "uploading", cx) {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Select files or folders to upload".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.enqueue_local_uploads(paths, cx);
            });
        })
        .detach();
    }

    pub(crate) fn handle_external_drop(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        if self.tabs.active().fs.is_none() {
            self.show_toast(Toast::info("Connect to a bookmark before dropping files"));
            cx.notify();
            return;
        }
        if !self.guard_tab_writable(self.tabs.active_id(), "uploading", cx) {
            return;
        }
        self.enqueue_local_uploads(paths.paths().to_vec(), cx);
    }

    pub(crate) fn enqueue_local_uploads(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "uploading", cx) {
            return;
        }
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let base = self.tabs.active().browser.current_path.clone();
        let queue = self.transfer_queue.clone();
        let tracker = Arc::clone(&self.verify_tracker);
        let rt = self.runtime.handle().clone();
        self.transfer_panel_open = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let base_walk = base.clone();
            let (dirs, items) = rt
                .spawn_blocking(move || collect_uploads(&paths, &base_walk))
                .await
                .unwrap_or_default();
            let count = items.len();
            let _ = rt
                .spawn(async move {
                    ensure_remote_dirs(Arc::clone(&fs), dirs).await;
                    for item in items {
                        if let Ok(mut guard) = tracker.lock() {
                            guard.record_origin(
                                Direction::Upload,
                                item.remote.clone(),
                                item.local.clone(),
                                Arc::clone(&fs),
                            );
                        }
                        queue.enqueue_upload(item.local, item.remote, item.size);
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if count > 0 {
                    app.show_toast(Toast::info(format!("Queued {count} upload(s)")));
                } else {
                    app.show_toast(Toast::info("No files found to upload"));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn prompt_download_selected(&mut self, cx: &mut Context<Self>) {
        if self.tabs.active().fs.is_none() {
            return;
        }
        let Some(entry) = self.tabs.active().browser.selected_entry().cloned() else {
            self.show_toast(Toast::info("Select a remote file to download"));
            cx.notify();
            return;
        };
        if entry.is_dir() {
            self.prompt_download_folder(entry.path, entry.name, cx);
            return;
        }
        let fs = self.tabs.active().fs.clone();
        let start_dir = directories_download_fallback();
        let rx = cx.prompt_for_new_path(&start_dir, Some(&entry.name));
        let size = entry.size.unwrap_or(0);
        let remote = entry.path;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(local_path))) = rx.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(fs) = fs {
                    if let Ok(mut guard) = app.verify_tracker.lock() {
                        guard.record_origin(
                            Direction::Download,
                            remote.clone(),
                            local_path.clone(),
                            fs,
                        );
                    }
                }
                app.transfer_queue
                    .enqueue_download(remote, local_path, size);
                app.transfer_panel_open = true;
                app.show_toast(Toast::info("Download queued"));
                cx.notify();
            });
        })
        .detach();
    }

    fn prompt_download_folder(
        &mut self,
        remote_root: RemotePath,
        folder_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select destination folder".into()),
        });
        let queue = self.transfer_queue.clone();
        let tracker = Arc::clone(&self.verify_tracker);
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(parent_dir) = paths.into_iter().next() else {
                return;
            };
            let Some(local_root) =
                crate::app_folder_dl::safe_local_child(&parent_dir, &folder_name)
            else {
                let _ = this.update(cx, |app, cx| {
                    app.show_toast(Toast::error("Invalid remote folder name for local path"));
                    cx.notify();
                });
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.show_toast(Toast::info(format!("Scanning \"{folder_name}\"…")));
                app.transfer_panel_open = true;
                cx.notify();
            });
            let result = rt
                .spawn(async move {
                    let collected = crate::app_folder_dl::collect_remote_downloads(
                        Arc::clone(&fs),
                        remote_root,
                        local_root,
                    )
                    .await?;
                    crate::app_folder_dl::ensure_local_dirs(collected.dirs)
                        .await
                        .map_err(gravbay_core::CoreError::Io)?;
                    let count = collected.items.len();
                    for item in collected.items {
                        if let Ok(mut guard) = tracker.lock() {
                            guard.record_origin(
                                Direction::Download,
                                item.remote.clone(),
                                item.local.clone(),
                                Arc::clone(&fs),
                            );
                        }
                        queue.enqueue_download(item.remote, item.local, item.size);
                    }
                    Ok::<(usize, bool), gravbay_core::CoreError>((count, collected.truncated))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(Ok((0, _))) => {
                        app.show_toast(Toast::info("Folder downloaded (no files inside)"));
                    }
                    Ok(Ok((count, true))) => {
                        app.show_toast(Toast::info(format!(
                            "Queued {count} file(s) — scan limit reached"
                        )));
                    }
                    Ok(Ok((count, false))) => {
                        app.show_toast(Toast::success(format!(
                            "Queued {count} file(s) to download"
                        )));
                    }
                    Ok(Err(err)) => {
                        app.show_toast(Toast::error(err.to_string()));
                    }
                    Err(err) => {
                        app.show_toast(Toast::error(format!("Download task failed: {err}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn resolve_conflict_modal(
        &mut self,
        job_id: TransferId,
        action: ConflictAction,
        cx: &mut Context<Self>,
    ) {
        let apply_to_all = self.conflict_apply_all;
        self.conflict_apply_all = false;
        self.modal = None;
        self.transfer_queue.resolve_conflict(
            job_id,
            ConflictDecision {
                action,
                apply_to_all,
            },
        );
        cx.notify();
    }
}

fn directories_download_fallback() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .map(|h| {
            let dl = h.join("Downloads");
            if dl.is_dir() {
                dl
            } else {
                h
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn collect_uploads(
    paths: &[PathBuf],
    remote_base: &RemotePath,
) -> (Vec<RemotePath>, Vec<UploadItem>) {
    let mut dirs = Vec::new();
    let mut items = Vec::new();
    for path in paths {
        collect_one(path, remote_base, &mut dirs, &mut items);
    }
    (dirs, items)
}

fn collect_one(
    local: &Path,
    remote_parent: &RemotePath,
    dirs: &mut Vec<RemotePath>,
    items: &mut Vec<UploadItem>,
) {
    let Some(name) = local.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let Ok(remote_target) = remote_parent.join(name) else {
        return;
    };
    let Ok(meta) = std::fs::metadata(local) else {
        return;
    };
    if meta.is_dir() {
        dirs.push(remote_target.clone());
        if let Ok(entries) = std::fs::read_dir(local) {
            for entry in entries.flatten() {
                collect_one(&entry.path(), &remote_target, dirs, items);
            }
        }
    } else if meta.is_file() {
        items.push(UploadItem {
            local: local.to_path_buf(),
            remote: remote_target,
            size: meta.len(),
        });
    }
}

async fn ensure_remote_dirs(fs: Arc<dyn RemoteFs>, mut dirs: Vec<RemotePath>) {
    if dirs.is_empty() {
        return;
    }
    // Group by depth so parent folders exist before children while siblings run concurrently.
    dirs.sort_by_key(|d| d.as_str().bytes().filter(|&b| b == b'/').count());
    let mut start = 0_usize;
    while start < dirs.len() {
        let depth = dirs[start].as_str().bytes().filter(|&b| b == b'/').count();
        let mut end = start + 1;
        while end < dirs.len()
            && dirs[end].as_str().bytes().filter(|&b| b == b'/').count() == depth
        {
            end += 1;
        }
        for chunk in dirs[start..end].chunks(6) {
            let mut set = tokio::task::JoinSet::new();
            for dir in chunk {
                let fs_c = Arc::clone(&fs);
                let dir_c = dir.clone();
                set.spawn(async move {
                    let _ = fs_c.mkdir(&dir_c).await;
                });
            }
            while set.join_next().await.is_some() {}
        }
        start = end;
    }
}
