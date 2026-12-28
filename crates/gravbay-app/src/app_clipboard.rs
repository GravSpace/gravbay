//! Protocol-agnostic streaming remote copy, paste, and multi-destination fan-out.

use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::{CoreError, CoreResult, RemoteEntry, RemoteFs, RemotePath};
use tokio::sync::Semaphore;

use crate::app::GravbayApp;
use crate::app_ops::spawn_list_dir;
use crate::state::clipboard::{CopyToDraft, RemoteClipboard};
use crate::state::Toast;

const COPY_CHUNK_SIZE: usize = 256 * 1024;
const MAX_PARALLEL_DESTS: usize = 3;
const MAX_UNIQUE_ATTEMPTS: usize = 999;

impl GravbayApp {
    /// Store the selected file/folder (or explicit entry) in the remote clipboard.
    pub(crate) fn copy_entry_to_clipboard(&mut self, entry: RemoteEntry, cx: &mut Context<Self>) {
        let tab = self.tabs.active();
        let Some(fs) = tab.fs.clone() else {
            self.show_toast(Toast::info("Connect to a server first"));
            cx.notify();
            return;
        };
        let label = tab
            .bookmark
            .as_ref()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "Server".to_string());
        let name = entry.name.clone();
        self.clipboard = Some(RemoteClipboard {
            source_label: label,
            source_fs: fs,
            entry,
        });
        self.show_toast(Toast::success(format!("Copied \"{name}\"")));
        cx.notify();
    }

    /// Copy the currently selected browser row to the remote clipboard.
    pub(crate) fn copy_selected_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.tabs.active().browser.selected_entry().cloned() else {
            self.show_toast(Toast::info("Select a file or folder to copy"));
            cx.notify();
            return;
        };
        self.copy_entry_to_clipboard(entry, cx);
    }

    /// Paste the clipboard entry into the active tab's current directory (`⌘V`).
    pub(crate) fn paste_clipboard_here(&mut self, cx: &mut Context<Self>) {
        let dest_dir = self.tabs.active().browser.current_path.clone();
        self.paste_clipboard_into(dest_dir, cx);
    }

    /// Paste the clipboard entry into an explicit directory on the active tab.
    pub(crate) fn paste_clipboard_into(&mut self, dest_dir: RemotePath, cx: &mut Context<Self>) {
        let Some(clip) = self.clipboard.clone() else {
            self.show_toast(Toast::info("Remote clipboard is empty"));
            cx.notify();
            return;
        };
        let tab = self.tabs.active();
        if tab.bookmark.as_ref().is_some_and(|b| b.read_only) {
            self.show_toast(Toast::info("Destination bookmark is read-only"));
            cx.notify();
            return;
        }
        let Some(dest_fs) = tab.fs.clone() else {
            self.show_toast(Toast::info("Connect to a destination tab before pasting"));
            cx.notify();
            return;
        };
        let dest_tab_id = tab.id;
        let dest_label = tab
            .bookmark
            .as_ref()
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "Destination".to_string());
        self.execute_copy_targets(
            clip,
            vec![(dest_tab_id, dest_label, dest_fs, dest_dir)],
            true,
            cx,
        );
    }

    /// Execute copy jobs across all checked destination paths in the `CopyTo` modal.
    pub(crate) fn confirm_copy_to(&mut self, draft: CopyToDraft, cx: &mut Context<Self>) {
        let Some(clip) = self.clipboard.clone() else {
            self.copy_inputs.clear();
            self.copy_subs.clear();
            self.modal = None;
            cx.notify();
            return;
        };
        let resolved = match draft.resolve_selected() {
            Ok(list) => list,
            Err(msg) => {
                self.show_toast(Toast::error(msg));
                cx.notify();
                return;
            }
        };
        let mut destinations = Vec::new();
        let mut skipped_ro = 0_usize;
        for (tab_id, label, path) in resolved {
            if let Some(tab) = self.tabs.tabs().iter().find(|t| t.id == tab_id) {
                if crate::app_tabs::tab_is_read_only(tab) {
                    skipped_ro += 1;
                    continue;
                }
                if let Some(fs) = tab.fs.clone() {
                    destinations.push((tab_id, label, fs, path));
                }
            }
        }
        if destinations.is_empty() {
            let msg = if skipped_ro > 0 {
                "Read-only destination: copy is disabled"
            } else {
                "Select at least one destination path"
            };
            self.show_toast(Toast::info(msg));
            cx.notify();
            return;
        }
        if skipped_ro > 0 {
            self.show_toast(Toast::info(format!(
                "Skipped {skipped_ro} read-only destination(s)"
            )));
        }
        self.copy_inputs.clear();
        self.copy_subs.clear();
        self.modal = None;
        self.execute_copy_targets(clip, destinations, draft.overwrite, cx);
    }

    fn execute_copy_targets(
        &mut self,
        clip: RemoteClipboard,
        destinations: Vec<(u64, String, Arc<dyn RemoteFs>, RemotePath)>,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        let total = destinations.len();
        let entry_name = clip.entry.name.clone();
        self.tabs.active_mut().status_text = if total == 1 {
            format!("Copying {entry_name}…")
        } else {
            format!("Copying {entry_name} to {total} paths…")
        };
        cx.notify();

        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let sem = Arc::new(Semaphore::new(MAX_PARALLEL_DESTS));
            let mut handles = Vec::with_capacity(destinations.len());
            for (tab_id, label, dest_fs, dest_dir) in destinations {
                let permit_sem = Arc::clone(&sem);
                let src_fs = Arc::clone(&clip.source_fs);
                let src_entry = clip.entry.clone();
                handles.push(rt.spawn(async move {
                    let _permit =
                        permit_sem
                            .acquire()
                            .await
                            .map_err(|e| CoreError::Connection {
                                message: e.to_string(),
                            })?;
                    let res =
                        copy_entry_streaming(src_fs, &src_entry, dest_fs, &dest_dir, overwrite)
                            .await;
                    Ok::<_, CoreError>((tab_id, label, dest_dir, res))
                }));
            }

            let mut ok_count = 0_usize;
            let mut refresh_targets: Vec<(u64, RemotePath)> = Vec::new();
            let mut failures: Vec<String> = Vec::new();
            for handle in handles {
                match handle.await {
                    Ok(Ok((tab_id, _label, dest_dir, Ok(())))) => {
                        ok_count += 1;
                        refresh_targets.push((tab_id, dest_dir));
                    }
                    Ok(Ok((_, label, dest_dir, Err(err)))) => {
                        failures.push(format!("{label} ({dest_dir}): {err}"));
                    }
                    Ok(Err(err)) => failures.push(err.to_string()),
                    Err(err) => failures.push(err.to_string()),
                }
            }

            let _ = this.update(cx, |app, cx| {
                let active_id = app.tabs.active_id();
                let active_path = app.tabs.active().browser.current_path.clone();
                let refresh_active = refresh_targets
                    .iter()
                    .any(|(tid, dir)| *tid == active_id && *dir == active_path);
                if refresh_active {
                    spawn_list_dir(app, active_path, false, cx);
                } else {
                    for (tid, dir) in &refresh_targets {
                        if *tid == active_id {
                            if let Some(tab) = app.tabs.by_id_mut(*tid) {
                                if tab.view_mode == crate::state::tree::BrowserViewMode::Tree {
                                    tab.tree.clear();
                                    let root = tab.browser.current_path.clone();
                                    spawn_list_dir(app, root, false, cx);
                                    break;
                                }
                            }
                        } else if let Some(tab) = app.tabs.by_id_mut(*tid) {
                            if tab.browser.current_path == *dir {
                                tab.status_text =
                                    format!("Received {entry_name} (refresh to view)");
                            }
                        }
                    }
                }
                if failures.is_empty() {
                    app.tabs.active_mut().status_text = format!("Copied {entry_name}");
                    app.show_toast(Toast::success(if total == 1 {
                        format!("Copied \"{entry_name}\"")
                    } else {
                        format!("Copied \"{entry_name}\" to {ok_count}/{total} paths")
                    }));
                } else {
                    let detail = failures.join(" · ");
                    app.tabs.active_mut().status_text = "Copy completed with errors".to_string();
                    app.show_toast(Toast::error(format!("Copied {ok_count}/{total}: {detail}")));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

async fn copy_entry_streaming(
    src_fs: Arc<dyn RemoteFs>,
    entry: &RemoteEntry,
    dest_fs: Arc<dyn RemoteFs>,
    dest_parent: &RemotePath,
    overwrite: bool,
) -> CoreResult<()> {
    let target = dest_parent.join(&entry.name)?;
    if entry.is_dir() {
        copy_dir_recursive(src_fs, &entry.path, dest_fs, &target, overwrite).await
    } else {
        copy_file_streaming(src_fs, &entry.path, dest_fs, &target, overwrite).await
    }
}

async fn copy_dir_recursive(
    src_fs: Arc<dyn RemoteFs>,
    src_dir: &RemotePath,
    dest_fs: Arc<dyn RemoteFs>,
    dest_dir: &RemotePath,
    overwrite: bool,
) -> CoreResult<()> {
    if src_dir == dest_dir && Arc::ptr_eq(&src_fs, &dest_fs) {
        return Err(CoreError::InvalidPath {
            path: dest_dir.to_string(),
            reason: "cannot copy a folder into itself".to_string(),
        });
    }
    ensure_dir(dest_fs.as_ref(), dest_dir).await?;
    let mut stack = vec![(src_dir.clone(), dest_dir.clone())];
    while let Some((cur_src, cur_dest)) = stack.pop() {
        let items = src_fs.list(&cur_src).await?;
        for item in items {
            let next_dest = cur_dest.join(&item.name)?;
            if item.is_dir() {
                ensure_dir(dest_fs.as_ref(), &next_dest).await?;
                stack.push((item.path, next_dest));
            } else {
                copy_file_streaming(
                    Arc::clone(&src_fs),
                    &item.path,
                    Arc::clone(&dest_fs),
                    &next_dest,
                    overwrite,
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn ensure_dir(dest_fs: &dyn RemoteFs, path: &RemotePath) -> CoreResult<()> {
    match dest_fs.mkdir(path).await {
        Ok(()) => Ok(()),
        Err(err) => {
            if dest_fs.stat(path).await.is_ok_and(|e| e.is_dir()) {
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}

async fn copy_file_streaming(
    src_fs: Arc<dyn RemoteFs>,
    src_path: &RemotePath,
    dest_fs: Arc<dyn RemoteFs>,
    dest_path: &RemotePath,
    overwrite: bool,
) -> CoreResult<()> {
    let same_target = src_path == dest_path && Arc::ptr_eq(&src_fs, &dest_fs);
    if same_target {
        let alt = find_unique_copy_path(dest_fs.as_ref(), dest_path).await?;
        return copy_file_bytes(src_fs.as_ref(), src_path, dest_fs.as_ref(), &alt).await;
    }
    if !overwrite && dest_fs.stat(dest_path).await.is_ok() {
        return Ok(());
    }
    copy_file_bytes(src_fs.as_ref(), src_path, dest_fs.as_ref(), dest_path).await
}

async fn find_unique_copy_path(
    dest_fs: &dyn RemoteFs,
    dest_path: &RemotePath,
) -> CoreResult<RemotePath> {
    let parent = dest_path.parent().unwrap_or_else(RemotePath::root);
    let name = dest_path.file_name();
    for idx in 1..=MAX_UNIQUE_ATTEMPTS {
        let candidate_name = format_copy_name(name, idx);
        let candidate = parent.join(&candidate_name)?;
        if dest_fs.stat(&candidate).await.is_err() {
            return Ok(candidate);
        }
    }
    Err(CoreError::InvalidPath {
        path: dest_path.to_string(),
        reason: "too many duplicate copies in this folder".to_string(),
    })
}

fn format_copy_name(name: &str, attempt: usize) -> String {
    let suffix = if attempt == 1 {
        " copy".to_string()
    } else {
        format!(" copy {attempt}")
    };
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}{suffix}.{ext}"),
        _ => format!("{name}{suffix}"),
    }
}

async fn copy_file_bytes(
    src_fs: &dyn RemoteFs,
    src_path: &RemotePath,
    dest_fs: &dyn RemoteFs,
    dest_path: &RemotePath,
) -> CoreResult<()> {
    let mut reader = src_fs.open_read(src_path, 0).await?;
    let mut writer = dest_fs.open_write(dest_path, 0, true).await?;
    let mut offset: u64 = 0;

    loop {
        let chunk = match reader.as_mut() {
            Some(r) => r.read_next(COPY_CHUNK_SIZE).await?,
            None => src_fs.read_chunk(src_path, offset, COPY_CHUNK_SIZE).await?,
        };
        if chunk.is_empty() {
            break;
        }
        if let Some(w) = writer.as_mut() {
            w.write_all(&chunk).await?;
        } else {
            dest_fs.write_chunk(dest_path, offset, &chunk).await?;
        }
        offset += chunk.len() as u64;
    }

    if let Some(w) = writer {
        w.finish().await?;
    } else if offset == 0 {
        dest_fs.write_chunk(dest_path, 0, &[]).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::format_copy_name;

    #[test]
    fn generates_unique_copy_names() {
        assert_eq!(format_copy_name("NOTE.txt", 1), "NOTE copy.txt");
        assert_eq!(format_copy_name("NOTE.txt", 2), "NOTE copy 2.txt");
        assert_eq!(format_copy_name("Makefile", 1), "Makefile copy");
        assert_eq!(format_copy_name(".env", 1), ".env copy");
    }
}
