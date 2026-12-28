//! Multi-tab lifecycle, remote editing, and UI preference persistence for `GravbayApp`.

use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::entry::format_bytes;
use gravbay_core::{RowDensity, ThemeMode};

use crate::app::GravbayApp;
use crate::remote_edit::EditEvent;
use crate::state::tabs::SessionTab;
use crate::state::Toast;

/// Return `true` when a tab's bookmark is flagged read-only (`N11`).
pub(crate) fn tab_is_read_only(tab: &SessionTab) -> bool {
    tab.bookmark.as_ref().is_some_and(|b| b.read_only)
}

impl GravbayApp {
    /// Return `false` and show a toast if `tab_id` belongs to a read-only bookmark.
    pub(crate) fn guard_tab_writable(
        &mut self,
        tab_id: u64,
        action: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tabs.by_id(tab_id).is_some_and(tab_is_read_only) {
            self.show_toast(Toast::info(format!(
                "Read-only bookmark: {action} is disabled"
            )));
            cx.notify();
            return false;
        }
        true
    }

    pub(crate) fn sync_queue_session(&mut self) {
        let tab = self.tabs.active();
        let bookmark = tab.bookmark.clone();
        let bookmark_id = bookmark.as_ref().map(|b| b.id.clone());
        let fs = tab.fs.clone();
        let factory = bookmark.map(|bm| {
            let chain = crate::app_pools_connect::resolve_jump_bookmarks(
                &bm,
                &self.bookmarks.config.bookmarks,
            )
            .unwrap_or_default();
            crate::reconnect::make_reconnect_factory(bm, chain, Arc::clone(&self.host_keys))
        });
        self.transfer_queue.set_session(bookmark_id, fs);
        self.transfer_queue.set_reconnect_factory(factory);
        crate::app_transfers::set_session_monitor_active(
            self.tabs.tabs().iter().any(|t| t.fs.is_some()),
        );
    }

    pub(crate) fn open_new_tab(&mut self, cx: &mut Context<Self>) {
        let show_hidden = self.bookmarks.config.show_hidden_files;
        self.tabs.open_tab(show_hidden);
        self.tab_switch_seq = self.tab_switch_seq.wrapping_add(1);
        self.sync_queue_session();
        cx.notify();
    }

    pub(crate) fn switch_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.tabs.switch_to(id) {
            self.tab_switch_seq = self.tab_switch_seq.wrapping_add(1);
            self.sync_queue_session();
            cx.notify();
        }
    }

    pub(crate) fn close_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        let show_hidden = self.bookmarks.config.show_hidden_files;
        if let Some(fs) = self.tabs.close_tab(id, show_hidden) {
            self.runtime.handle().spawn(async move {
                let _ = fs.close().await;
            });
        }
        self.tab_switch_seq = self.tab_switch_seq.wrapping_add(1);
        self.sync_queue_session();
        cx.notify();
    }

    pub(crate) fn disconnect_bookmark(&mut self, bookmark_id: &str, cx: &mut Context<Self>) {
        let show_hidden = self.bookmarks.config.show_hidden_files;
        let label = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .find(|b| b.id == bookmark_id)
            .map(|b| b.name.clone());
        let closed = self.tabs.close_bookmark_tabs(bookmark_id, show_hidden);
        if closed.is_empty() {
            return;
        }
        for fs in closed {
            self.runtime.handle().spawn(async move {
                let _ = fs.close().await;
            });
        }
        self.tab_switch_seq = self.tab_switch_seq.wrapping_add(1);
        self.sync_queue_session();
        if let Some(name) = label {
            self.show_toast(Toast::info(format!("Disconnected {name}")));
        }
        cx.notify();
    }

    pub(crate) fn focus_or_connect_bookmark(&mut self, bookmark_id: &str, cx: &mut Context<Self>) {
        if let Some(tab_id) = self.tabs.find_tab_by_bookmark(bookmark_id) {
            if let Some(tab) = self.tabs.tabs().iter().find(|t| t.id == tab_id) {
                if tab.conn_state() == crate::state::tabs::TabConnState::Connected {
                    self.switch_tab(tab_id, cx);
                    return;
                }
            }
            self.switch_tab(tab_id, cx);
        }
        if let Some(bm) = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .find(|b| b.id == bookmark_id)
            .cloned()
        {
            crate::app_ops::spawn_connect(self, bm, cx);
        }
    }

    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.is_dark = !self.is_dark;
        crate::theme::sync_component_theme(self.is_dark, cx);
        self.bookmarks.config.theme = if self.is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let _ = self.bookmarks.save();
        cx.notify();
    }

    pub(crate) fn toggle_reduce_motion(&mut self, cx: &mut Context<Self>) {
        let next = !self.bookmarks.config.reduce_motion;
        self.bookmarks.config.reduce_motion = next;
        let _ = self.bookmarks.save();
        self.show_toast(Toast::info(if next {
            "Reduce motion enabled"
        } else {
            "Reduce motion disabled"
        }));
        cx.notify();
    }

    pub(crate) fn toggle_row_density(&mut self, cx: &mut Context<Self>) {
        let next = match self.bookmarks.config.row_density {
            RowDensity::Compact => RowDensity::Comfortable,
            RowDensity::Comfortable => RowDensity::Compact,
        };
        self.bookmarks.config.row_density = next;
        let _ = self.bookmarks.save();
        let label = match next {
            RowDensity::Compact => "Row density: compact (24 px)",
            RowDensity::Comfortable => "Row density: comfortable (28 px)",
        };
        self.show_toast(Toast::info(label));
        cx.notify();
    }

    pub(crate) fn start_remote_edit(&mut self, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "remote edit", cx) {
            return;
        }
        let tab = self.tabs.active();
        let Some(fs) = tab.fs.clone() else {
            self.show_toast(Toast::info("Connect to a bookmark before editing files"));
            cx.notify();
            return;
        };
        let Some(entry) = tab.browser.selected_entry().cloned() else {
            self.show_toast(Toast::info("Select a file to edit"));
            cx.notify();
            return;
        };
        if entry.is_dir() {
            self.show_toast(Toast::info("Select a file, not a folder"));
            cx.notify();
            return;
        }
        let rt = self.runtime.handle().clone();
        let remote = entry.path;
        let name = entry.name;
        let manager = Arc::clone(&self.remote_edit);
        self.tabs.active_mut().status_text = format!("Opening {name}…");
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let mut mgr = manager.lock().await;
                    mgr.open_and_watch(fs, remote, &name, rt_clone_or_handle())
                        .await
                })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(Ok(local_path)) => {
                    let label = local_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file");
                    app.tabs.active_mut().status_text = format!("Editing {label}");
                    app.show_toast(Toast::success(format!(
                        "Opened {label} (auto-uploads on save)"
                    )));
                    cx.notify();
                }
                Ok(Err(err)) => {
                    app.tabs.active_mut().status_text = "Remote edit failed".to_string();
                    app.show_toast(Toast::error(err.to_string()));
                    cx.notify();
                }
                Err(err) => {
                    app.tabs.active_mut().status_text = "Remote edit failed".to_string();
                    app.show_toast(Toast::error(err.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn drain_edit_events(&mut self) -> bool {
        let events = {
            let Ok(mgr) = self.remote_edit.try_lock() else {
                return false;
            };
            mgr.drain_events()
        };
        if events.is_empty() {
            return false;
        }
        for ev in events {
            match ev {
                EditEvent::Saved { remote, bytes } => {
                    let name = remote.file_name();
                    let msg = format!("Uploaded {name} ({})", format_bytes(bytes));
                    self.tabs.active_mut().status_text = msg.clone();
                    self.show_toast(Toast::success(msg));
                }
                EditEvent::Failed { remote, error } => {
                    let name = remote.file_name();
                    self.tabs.active_mut().status_text = format!("Upload failed: {name}");
                    self.show_toast(Toast::error(format!("Auto-upload {name} failed: {error}")));
                }
            }
        }
        true
    }
}

fn rt_clone_or_handle() -> tokio::runtime::Handle {
    tokio::runtime::Handle::current()
}
