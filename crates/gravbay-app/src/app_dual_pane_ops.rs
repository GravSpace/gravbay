//! Dual-Pane tab management and two-way streaming copy actions (`N6`).

use gpui_kit::Context;
use gravbay_core::RemotePath;

use crate::app::GravbayApp;
use crate::state::Toast;

impl GravbayApp {
    /// Toggle the secondary Dual-Pane tab panel beside the active browser pane.
    pub(crate) fn toggle_dual_pane(&mut self, cx: &mut Context<Self>) {
        self.dual_pane_open = !self.dual_pane_open;
        if self.dual_pane_open {
            self.ensure_dual_tab_selection();
            if self.dual_tab_id.is_none() {
                self.show_toast(Toast::info(
                    "Open a second tab (e.g. Local Folder or server) for Dual-Pane",
                ));
            }
        }
        cx.notify();
    }

    pub(crate) fn ensure_dual_tab_selection(&mut self) {
        let active = self.tabs.active_id();
        let prev = self.dual_tab_id;
        let valid = prev.is_some_and(|id| id != active && self.tabs.by_id(id).is_some());
        if !valid {
            self.dual_tab_id = self
                .tabs
                .tabs()
                .iter()
                .find(|t| t.id != active && t.fs.is_some())
                .or_else(|| self.tabs.tabs().iter().find(|t| t.id != active))
                .map(|t| t.id);
            if self.dual_tab_id != prev {
                self.dual_pane_limit = 500;
            }
        }
    }

    /// Swap active tab with the secondary Dual-Pane tab (`N6`).
    pub(crate) fn swap_dual_panes(&mut self, cx: &mut Context<Self>) {
        let Some(target_id) = self.dual_tab_id else {
            return;
        };
        let prev_active = self.tabs.active_id();
        if prev_active == target_id {
            return;
        }
        if self.tabs.switch_to(target_id) {
            self.dual_tab_id = Some(prev_active);
            self.dual_pane_limit = 500;
            self.sync_queue_session();
            cx.notify();
        }
    }

    /// Cycle the secondary Dual-Pane tab across other open tabs (`N6`).
    pub(crate) fn cycle_dual_pane_tab(&mut self, cx: &mut Context<Self>) {
        let active = self.tabs.active_id();
        let others: Vec<u64> = self
            .tabs
            .tabs()
            .iter()
            .filter(|t| t.id != active)
            .map(|t| t.id)
            .collect();
        if others.is_empty() {
            return;
        }
        let next = match self
            .dual_tab_id
            .and_then(|cur| others.iter().position(|&id| id == cur))
        {
            Some(i) => others[(i + 1) % others.len()],
            None => others[0],
        };
        self.dual_tab_id = Some(next);
        self.dual_pane_limit = 500;
        cx.notify();
    }

    /// Copy the selected file from the right pane back into the active left pane (`N6`).
    pub(crate) fn copy_dual_pane_to_active(&mut self, cx: &mut Context<Self>) {
        let Some(src_tab_id) = self.dual_tab_id else {
            return;
        };
        let Some((src_fs, entry)) = self.tabs.by_id(src_tab_id).and_then(|t| {
            let e = t.browser.selected_entry()?.clone();
            Some((t.fs.clone()?, e))
        }) else {
            self.show_toast(Toast::info("Select a file in the right pane first"));
            cx.notify();
            return;
        };
        if entry.is_dir() {
            self.show_toast(Toast::info("Select a file (not a folder) to copy ←"));
            cx.notify();
            return;
        }
        if self
            .tabs
            .active()
            .bookmark
            .as_ref()
            .is_some_and(|b| b.read_only)
        {
            self.show_toast(Toast::info("Left pane bookmark is read-only"));
            cx.notify();
            return;
        }
        let Some(dst_fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let dst_dir = self.tabs.active().browser.current_path.clone();
        let active_id = self.tabs.active_id();
        self.spawn_pane_copy(src_fs, dst_fs, entry.path, dst_dir, entry.name, active_id, "left", cx);
    }

    /// Copy the currently selected file from the active pane into the secondary pane's folder.
    pub(crate) fn copy_selected_to_dual_pane(&mut self, cx: &mut Context<Self>) {
        let Some(target_id) = self.dual_tab_id else {
            return;
        };
        let Some(entry) = self.tabs.active().browser.selected_entry().cloned() else {
            self.show_toast(Toast::info("Select a file to copy to the right pane"));
            cx.notify();
            return;
        };
        if entry.is_dir() {
            self.show_toast(Toast::info(
                "Use Folder Sync for directories or select a file",
            ));
            cx.notify();
            return;
        }
        let Some(src_fs) = self.tabs.active().fs.clone() else {
            return;
        };
        if self
            .tabs
            .by_id(target_id)
            .and_then(|t| t.bookmark.as_ref())
            .is_some_and(|b| b.read_only)
        {
            self.show_toast(Toast::info("Right pane bookmark is read-only"));
            cx.notify();
            return;
        }
        let Some((dst_fs, dst_dir)) = self
            .tabs
            .by_id(target_id)
            .and_then(|t| t.fs.clone().map(|f| (f, t.browser.current_path.clone())))
        else {
            self.show_toast(Toast::info("Right pane tab is not connected"));
            cx.notify();
            return;
        };
        self.spawn_pane_copy(src_fs, dst_fs, entry.path, dst_dir, entry.name, target_id, "right", cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_pane_copy(
        &mut self,
        src_fs: std::sync::Arc<dyn gravbay_core::RemoteFs>,
        dst_fs: std::sync::Arc<dyn gravbay_core::RemoteFs>,
        src_path: RemotePath,
        dst_dir: RemotePath,
        name: String,
        refresh_tab_id: u64,
        side: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Ok(dst_path) = dst_dir.join(&name) else {
            return;
        };
        let rt = self.runtime.handle().clone();
        self.show_toast(Toast::info(format!("Copying {name} to {side} pane…")));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    crate::remote_edit::stream_copy(
                        src_fs.as_ref(),
                        &src_path,
                        dst_fs.as_ref(),
                        &dst_path,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(Ok(_)) => {
                        app.show_toast(Toast::success(format!("Copied {name} to {side} pane")));
                        app.refresh_tab_by_id(refresh_tab_id, cx);
                    }
                    Ok(Err(err)) => app.show_toast(Toast::error(err.to_string())),
                    Err(err) => app.show_toast(Toast::error(format!("Copy failed: {err}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_tab_by_id(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some((fs, path)) = self
            .tabs
            .by_id(tab_id)
            .and_then(|t| t.fs.clone().map(|f| (f, t.browser.current_path.clone())))
        else {
            return;
        };
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { fs.list(&path).await }).await;
            let _ = this.update(cx, |app, cx| {
                if let (Ok(Ok(entries)), Some(tab)) = (res, app.tabs.by_id_mut(tab_id)) {
                    let cur = tab.browser.current_path.clone();
                    tab.browser.set_folder(cur, entries, false);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn navigate_dual_tab(
        &mut self,
        target_id: u64,
        path: RemotePath,
        cx: &mut Context<Self>,
    ) {
        let Some(fs) = self.tabs.by_id(target_id).and_then(|t| t.fs.clone()) else {
            return;
        };
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let p_req = path.clone();
            let res = rt.spawn(async move { fs.list(&p_req).await }).await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(Ok(entries)) => {
                    if let Some(tab) = app.tabs.by_id_mut(target_id) {
                        tab.browser.set_folder(path, entries, true);
                        app.dual_pane_limit = 500;
                        cx.notify();
                    }
                }
                Ok(Err(err)) => {
                    app.show_toast(Toast::error(format!("Right pane: {err}")));
                    cx.notify();
                }
                Err(err) => {
                    app.show_toast(Toast::error(format!("Right pane: {err}")));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
