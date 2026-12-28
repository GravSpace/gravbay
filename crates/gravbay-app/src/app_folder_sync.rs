//! Folder Sync / Mirror dry-run diff engine and executor (`F9` / `N7`).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::{RemoteEntry, RemotePath};

use crate::app::GravbayApp;
use crate::state::{ActiveModal, Toast};

const DEFAULT_EXCLUDES: &[&str] = &[".git", "node_modules", "target", ".DS_Store", "__pycache__"];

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
    pub ignore_defaults: bool,
    pub mirror_delete: bool,
    pub items: Vec<SyncDiffItem>,
    pub running: bool,
    pub cancel_flag: Arc<AtomicBool>,
}

/// Pure comparison of files between `source` and `dest` directories with exclude & mirror flags.
pub fn compute_folder_sync_diff_opts(
    source: &[RemoteEntry],
    dest: &[RemoteEntry],
    ignore_defaults: bool,
    mirror_delete: bool,
) -> Vec<SyncDiffItem> {
    let is_excluded = |name: &str| {
        ignore_defaults && DEFAULT_EXCLUDES.contains(&name)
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
            ignore_defaults: true,
            mirror_delete: false,
            items,
            running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }));
        cx.notify();
    }

    pub(crate) fn toggle_sync_ignore(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            d.ignore_defaults = !d.ignore_defaults;
            d.items = compute_folder_sync_diff_opts(
                &d.source_entries,
                &d.target_entries,
                d.ignore_defaults,
                d.mirror_delete,
            );
            cx.notify();
        }
    }

    pub(crate) fn toggle_sync_mirror(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::FolderSync(d)) = self.modal.as_mut() {
            d.mirror_delete = !d.mirror_delete;
            d.items = compute_folder_sync_diff_opts(
                &d.source_entries,
                &d.target_entries,
                d.ignore_defaults,
                d.mirror_delete,
            );
            cx.notify();
        }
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
        if draft.running {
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
            let (ok_count, err_count, cancelled) = rt
                .spawn(async move {
                    let mut ok = 0_usize;
                    let mut err = 0_usize;
                    let mut cancelled = false;
                    for (name, op) in to_sync {
                        if cancel_flag.load(Ordering::Acquire) {
                            cancelled = true;
                            break;
                        }
                        let (Ok(src), Ok(dst)) = (src_dir.join(&name), dst_dir.join(&name)) else {
                            err += 1;
                            continue;
                        };
                        let res = if op == SyncOp::Delete {
                            dst_fs.remove(&dst, false).await.map(|()| 0)
                        } else {
                            crate::remote_edit::stream_copy(
                                src_fs.as_ref(),
                                &src,
                                dst_fs.as_ref(),
                                &dst,
                            )
                            .await
                        };
                        if res.is_ok() {
                            ok += 1;
                        } else {
                            err += 1;
                        }
                    }
                    (ok, err, cancelled)
                })
                .await
                .unwrap_or((0, 1, false));
            let _ = this.update(cx, |app, cx| {
                app.modal = None;
                let msg = if cancelled {
                    format!("Sync cancelled after {ok_count} file(s)")
                } else if err_count == 0 {
                    format!("Synced {ok_count} file(s)")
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
