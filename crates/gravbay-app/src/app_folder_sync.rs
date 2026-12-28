//! Folder Sync / Mirror dry-run diff engine and executor (`F9` / `N7`).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::{RemoteEntry, RemotePath};

use crate::app::GravbayApp;
use crate::folder_sync_walk::{ensure_remote_parent, join_relative, walk_relative_files, DEFAULT_EXCLUDES};
use crate::state::{ActiveModal, Toast};

/// Action proposed by comparing a source directory listing to a destination listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOp {
    Copy,
    Update,
    Delete,
    Skip,
}

impl SyncOp {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Copy => "New",
            Self::Update => "Update",
            Self::Delete => "Delete",
            Self::Skip => "Same",
        }
    }
}

/// One file comparison result displayed in the Folder Sync modal.
#[derive(Debug, Clone)]
pub struct SyncDiffItem {
    pub name: String,
    pub op: SyncOp,
    pub size: Option<u64>,
    pub selected: bool,
}

/// Interactive state for the Folder Sync dry-run modal.
#[derive(Debug, Clone)]
pub struct FolderSyncDraft {
    pub target_tab_id: u64,
    pub source_label: String,
    pub target_label: String,
    pub source_dir: RemotePath,
    pub target_dir: RemotePath,
    pub source_entries: Vec<RemoteEntry>,
    pub target_entries: Vec<RemoteEntry>,
    pub recursive_source: Option<Vec<RemoteEntry>>,
    pub recursive_target: Option<Vec<RemoteEntry>>,
    pub ignore_defaults: bool,
    pub mirror_delete: bool,
    pub recursive: bool,
    pub scanning: bool,
    pub truncated: bool,
    pub items: Vec<SyncDiffItem>,
    pub running: bool,
    pub cancel_flag: Arc<AtomicBool>,
}

impl FolderSyncDraft {
    fn active_entries(&self) -> (&[RemoteEntry], &[RemoteEntry]) {
        if self.recursive {
            if let (Some(s), Some(t)) = (
                self.recursive_source.as_deref(),
                self.recursive_target.as_deref(),
            ) {
                return (s, t);
            }
        }
        (&self.source_entries, &self.target_entries)
    }

    fn recompute(&mut self) {
        let (src, dst) = self.active_entries();
        self.items =
            compute_folder_sync_diff_opts(src, dst, self.ignore_defaults, self.mirror_delete);
    }
}

/// Pure comparison of files between `source` and `dest` directories with exclude & mirror flags.
pub fn compute_folder_sync_diff_opts(
    source: &[RemoteEntry],
    dest: &[RemoteEntry],
    ignore_defaults: bool,
    mirror_delete: bool,
) -> Vec<SyncDiffItem> {
    let is_excluded = |name: &str| {
        ignore_defaults && name.split('/').any(|seg| DEFAULT_EXCLUDES.contains(&seg))
    };
    let dest_map: HashMap<&str, &RemoteEntry> = dest
        .iter()
        .filter(|e| !e.is_dir() && !is_excluded(&e.name))
        .map(|e| (e.name.as_str(), e))
        .collect();
    let mut seen_src: HashSet<&str> = HashSet::new();
    let mut items = Vec::new();
    for src in source.iter().filter(|e| !e.is_dir() && !is_excluded(&e.name)) {
        seen_src.insert(src.name.as_str());
        let op = match dest_map.get(src.name.as_str()) {
            None => SyncOp::Copy,
            Some(dst) => {
                let size_diff = src.size != dst.size;
                let src_newer = match (src.modified, dst.modified) {
                    (Some(s), Some(d)) => s > d,
                    _ => false,
                };
                if size_diff || src_newer {
                    SyncOp::Update
                } else {
                    SyncOp::Skip
                }
            }
        };
        items.push(SyncDiffItem {
            name: src.name.clone(),
            selected: op != SyncOp::Skip,
            op,
            size: src.size,
        });
    }
    if mirror_delete {
        for dst in dest.iter().filter(|e| !e.is_dir() && !is_excluded(&e.name)) {
            if !seen_src.contains(dst.name.as_str()) {
                items.push(SyncDiffItem {
                    name: dst.name.clone(),
                    op: SyncOp::Delete,
                    size: dst.size,
                    selected: true,
                });
            }
        }
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    items
}

impl GravbayApp {
    /// Open the dry-run Folder Sync modal comparing active tab → dual/other connected tab.
    pub(crate) fn open_folder_sync_modal(&mut self, cx: &mut Context<Self>) {
        self.ensure_dual_tab_selection();
        let active_id = self.tabs.active_id();
        let Some(target_id) = self
            .dual_tab_id
            .filter(|&id| id != active_id)
            .filter(|&id| self.tabs.by_id(id).is_some_and(|t| t.fs.is_some()))
        else {
            self.show_toast(Toast::info(
                "Connect a second tab first to run Folder Sync",
            ));
            cx.notify();
            return;
        };
        if !self.guard_tab_writable(target_id, "folder sync", cx) {
            return;
        }
        let active = self.tabs.active();
        if active.fs.is_none() {
            return;
        }
        let Some(target) = self.tabs.by_id(target_id) else {
            return;
        };
        let source_entries = active.browser.entries.clone();
        let target_entries = target.browser.entries.clone();
        let items = compute_folder_sync_diff_opts(&source_entries, &target_entries, true, false);
        let source_label = active
            .bookmark
            .as_ref()
            .map(|b| format!("{}:{}", b.name, active.browser.current_path))
            .unwrap_or_else(|| active.browser.current_path.to_string());
        let target_label = target
            .bookmark
            .as_ref()
            .map(|b| format!("{}:{}", b.name, target.browser.current_path))
            .unwrap_or_else(|| target.browser.current_path.to_string());
        self.modal = Some(ActiveModal::FolderSync(FolderSyncDraft {
            target_tab_id: target_id,
            source_label,
            target_label,
            source_dir: active.browser.current_path.clone(),
            target_dir: target.browser.current_path.clone(),
            source_entries: source_entries.as_ref().clone(),
            target_entries: target_entries.as_ref().clone(),
            recursive_source: None,
            recursive_target: None,
            ignore_defaults: true,
            mirror_delete: false,
            recursive: false,
            scanning: false,
            truncated: false,
            items,
            running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }));
        cx.notify();
    }

    pub(crate) fn toggle_sync_ignore(&mut self, cx: &mut Context<Self>) {
        let needs_rescan = match self.modal.as_mut() {
            Some(ActiveModal::FolderSync(d)) if !d.running && !d.scanning => {
                let was_ignoring = d.ignore_defaults;
                d.ignore_defaults = !d.ignore_defaults;
                let rescan = d.recursive && was_ignoring && !d.ignore_defaults;
                if rescan {
                    d.recursive_source = None;
                    d.recursive_target = None;
                } else {
                    d.recompute();
                }
                rescan
            }
            _ => return,
        };
        if needs_rescan {
            self.start_recursive_scan(true, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn toggle_sync_mirror(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            d.mirror_delete = !d.mirror_delete;
            d.recompute();
            cx.notify();
        }
    }

    pub(crate) fn toggle_sync_recursive(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() else {
            return;
        };
        if d.running || d.scanning {
            return;
        }
        d.recursive = !d.recursive;
        if !d.recursive {
            d.truncated = false;
            d.recompute();
            cx.notify();
            return;
        }
        if d.recursive_source.is_some() && d.recursive_target.is_some() {
            d.recompute();
            cx.notify();
            return;
        }
        self.start_recursive_scan(false, cx);
    }

    fn start_recursive_scan(&mut self, revert_ignore_on_err: bool, cx: &mut Context<Self>) {
        let Some(ActiveModal::FolderSync(d)) = self.modal.as_ref() else {
            return;
        };
        let Some(src_fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let Some(dst_fs) = self.tabs.by_id(d.target_tab_id).and_then(|t| t.fs.clone()) else {
            return;
        };
        let (src_dir, dst_dir, ignore) =
            (d.source_dir.clone(), d.target_dir.clone(), d.ignore_defaults);
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            d.scanning = true;
        }
        let rt = self.runtime.handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let (s_res, t_res) = tokio::join!(
                        walk_relative_files(src_fs, src_dir, ignore),
                        walk_relative_files(dst_fs, dst_dir, ignore),
                    );
                    Ok::<_, gravbay_core::CoreError>((s_res?, t_res?))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::FolderSync(d)) = app.modal.as_mut() {
                    d.scanning = false;
                    let err_msg = match res {
                        Ok(Ok(((s_files, s_trunc), (t_files, t_trunc)))) => {
                            d.recursive_source = Some(s_files);
                            d.recursive_target = Some(t_files);
                            d.truncated = s_trunc || t_trunc;
                            d.recompute();
                            None
                        }
                        Ok(Err(err)) => Some(err.to_string()),
                        Err(err) => Some(err.to_string()),
                    };
                    if let Some(err) = err_msg {
                        if revert_ignore_on_err {
                            d.ignore_defaults = true;
                        } else {
                            d.recursive = false;
                        }
                        app.show_toast(Toast::error(format!("Subfolder scan failed: {err}")));
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn toggle_sync_item(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            if let Some(item) = d.items.get_mut(idx) {
                if item.op != SyncOp::Skip {
                    item.selected = !item.selected;
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn cancel_folder_sync(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_ref() {
            if d.running {
                d.cancel_flag.store(true, Ordering::Release);
                return;
            }
        }
        self.modal = None;
        cx.notify();
    }

    /// Execute selected `Copy`, `Update`, and optional `Delete` items from the modal.
    pub(crate) fn run_folder_sync(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::FolderSync(draft)) = self.modal.clone() else {
            return;
        };
        if draft.running || draft.scanning {
            return;
        }
        if !self.guard_tab_writable(draft.target_tab_id, "folder sync", cx) {
            return;
        }
        let to_sync: Vec<(String, SyncOp)> = draft
            .items
            .iter()
            .filter(|i| i.selected && i.op != SyncOp::Skip)
            .map(|i| (i.name.clone(), i.op))
            .collect();
        if to_sync.is_empty() {
            self.show_toast(Toast::info("No files selected to sync"));
            cx.notify();
            return;
        }
        let Some(src_fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let Some(dst_fs) = self
            .tabs
            .by_id(draft.target_tab_id)
            .and_then(|t| t.fs.clone())
        else {
            return;
        };
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            d.running = true;
            d.cancel_flag.store(false, Ordering::Release);
        }
        let src_dir = draft.source_dir.clone();
        let dst_dir = draft.target_dir.clone();
        let target_id = draft.target_tab_id;
        let cancel_flag = Arc::clone(&draft.cancel_flag);
        let notify_done = self.bookmarks.config.notify_on_complete;
        let rt = self.runtime.handle().clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (ok_count, err_count, last_err, cancelled) = rt
                .spawn(async move {
                    let mut ok = 0_usize;
                    let mut err = 0_usize;
                    let mut last_err: Option<String> = None;
                    let mut cancelled = false;
                    let mut created_dirs = HashSet::new();
                    for (name, op) in to_sync {
                        if cancel_flag.load(Ordering::Acquire) {
                            cancelled = true;
                            break;
                        }
                        let (Ok(src), Ok(dst)) =
                            (join_relative(&src_dir, &name), join_relative(&dst_dir, &name))
                        else {
                            err += 1;
                            continue;
                        };
                        let res = if op == SyncOp::Delete {
                            dst_fs.remove(&dst, false).await.map(|()| 0)
                        } else {
                            match ensure_remote_parent(
                                dst_fs.as_ref(),
                                &dst_dir,
                                &name,
                                &mut created_dirs,
                            )
                            .await
                            {
                                Ok(()) => {
                                    crate::remote_edit::stream_copy(
                                        src_fs.as_ref(),
                                        &src,
                                        dst_fs.as_ref(),
                                        &dst,
                                    )
                                    .await
                                }
                                Err(e) => Err(e),
                            }
                        };
                        match res {
                            Ok(_) => ok += 1,
                            Err(e) => {
                                last_err = Some(e.to_string());
                                err += 1;
                            }
                        }
                    }
                    (ok, err, last_err, cancelled)
                })
                .await
                .unwrap_or((0, 1, None, false));
            let _ = this.update(cx, |app, cx| {
                app.modal = None;
                let msg = if cancelled {
                    format!("Sync cancelled after {ok_count} file(s)")
                } else if err_count == 0 {
                    format!("Synced {ok_count} file(s)")
                } else if let Some(detail) = last_err {
                    format!("Synced {ok_count} file(s), {err_count} failed ({detail})")
                } else {
                    format!("Synced {ok_count} file(s), {err_count} failed")
                };
                if notify_done {
                    crate::notify_os::send_os_notification("Gravbay folder sync", &msg);
                }
                app.show_toast(if err_count == 0 && !cancelled {
                    Toast::success(msg)
                } else {
                    Toast::info(msg)
                });
                app.refresh_tab_by_id(target_id, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravbay_core::EntryKind;

    fn file(name: &str, size: u64) -> RemoteEntry {
        RemoteEntry {
            name: name.to_string(),
            path: RemotePath::parse(&format!("/{name}")).expect("valid"),
            kind: EntryKind::File,
            size: Some(size),
            modified: None,
            permissions: None,
            owner: None,
        }
    }

    #[test]
    fn computes_diff_with_excludes_and_mirror_delete() {
        let src = vec![
            file("a.txt", 10),
            file("b.txt", 20),
            file("c.txt", 30),
            file(".DS_Store", 6148),
        ];
        let dst = vec![file("a.txt", 10), file("b.txt", 15), file("old.txt", 5)];
        let diff = compute_folder_sync_diff_opts(&src, &dst, true, true);
        assert_eq!(diff.len(), 4);
        assert!(diff.iter().all(|i| i.name != ".DS_Store"));
        assert_eq!(diff[0].op, SyncOp::Skip);
        assert_eq!(diff[1].op, SyncOp::Update);
        assert_eq!(diff[2].op, SyncOp::Copy);
        assert_eq!(diff[3].op, SyncOp::Delete);
    }
}
