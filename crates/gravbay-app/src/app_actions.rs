//! Keyboard action handlers attached to the root `GravbayApp` view.

use gpui_kit::{Context, Div, InteractiveElement};

use crate::actions::{
    CloseModal, CloseTab, CopyRemoteItem, CopyRemotePath, CopyToTabs, DeleteSelected, EditSelected,
    FocusFilter, GoBack, GoForward, NewBookmark, NewFolder, NewTab, OpenSelected, PasteRemoteItem,
    PreviewSelected, RefreshDir, RenameSelected, SavePreview, SelectNext, SelectPrev,
    ToggleCommandPalette, ToggleHiddenFiles, ToggleTheme, ToggleTransferPanel, ToggleTreeView,
};
use crate::app::GravbayApp;
use crate::app_ops::spawn_list_dir;
use crate::state::{ActiveModal, BookmarkDraft, TextPromptKind};

impl GravbayApp {
    fn active_is_read_only(&self) -> bool {
        self.tabs
            .active()
            .bookmark
            .as_ref()
            .is_some_and(|b| b.read_only)
    }

    fn active_can_write(&self) -> bool {
        !self.active_is_read_only()
            && self
                .tabs
                .active()
                .fs
                .as_ref()
                .is_some_and(|fs| fs.capabilities().supports_write)
    }

    fn active_can_rename(&self) -> bool {
        !self.active_is_read_only()
            && self
                .tabs
                .active()
                .fs
                .as_ref()
                .is_some_and(|fs| fs.capabilities().supports_rename)
    }

    fn modal_blocks_action(&self, cx: &mut Context<Self>) -> bool {
        if self.modal.is_some() {
            cx.propagate();
            true
        } else {
            false
        }
    }

    pub(crate) fn attach_actions(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &ToggleCommandPalette, w, cx| {
            if matches!(this.modal, Some(ActiveModal::CommandPalette { .. })) {
                this.close_modal_and_refocus(w, cx);
                return;
            }
            if this.modal_blocks_action(cx) {
                return;
            }
            this.open_prompt(
                ActiveModal::CommandPalette {
                    query: String::new(),
                },
                "Type a command…",
                "",
                w,
                cx,
            );
        }))
        .on_action(cx.listener(|this, _: &FocusFilter, w, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.open_filter_bar(w, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleHiddenFiles, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.tabs.active_mut().browser.toggle_hidden();
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &RefreshDir, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            let path = this.tabs.active().browser.current_path.clone();
            spawn_list_dir(this, path, false, cx);
        }))
        .on_action(cx.listener(|this, _: &NewFolder, w, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if this.active_can_rename() {
                this.open_prompt(
                    ActiveModal::TextPrompt {
                        kind: TextPromptKind::NewFolder,
                    },
                    "Folder name",
                    "",
                    w,
                    cx,
                );
            }
        }))
        .on_action(cx.listener(|this, _: &NewBookmark, w, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.open_bookmark_form(BookmarkDraft::empty(), w, cx);
        }))
        .on_action(cx.listener(|this, _: &NewTab, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.open_new_tab(cx);
        }))
        .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            let id = this.tabs.active_id();
            this.close_tab(id, cx);
        }))
        .on_action(cx.listener(|this, _: &EditSelected, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.start_remote_edit(cx);
        }))
        .on_action(cx.listener(|this, _: &SavePreview, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if this.preview.as_ref().is_some_and(|p| p.editing) {
                this.save_active_preview(cx);
            } else {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|this, _: &PreviewSelected, _, cx| {
            let blocked = this.modal.is_some() || this.preview.as_ref().is_some_and(|p| p.editing);
            if blocked {
                cx.propagate();
                return;
            }
            if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                if !entry.is_dir() {
                    this.open_preview(entry, false, cx);
                }
            }
        }))
        .on_action(cx.listener(|this, _: &CopyRemotePath, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.copy_selected_path(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &CopyRemoteItem, _, cx| {
            let blocked = this.modal.is_some() || this.preview.as_ref().is_some_and(|p| p.editing);
            if blocked {
                cx.propagate();
                return;
            }
            this.copy_selected_to_clipboard(cx);
        }))
        .on_action(cx.listener(|this, _: &PasteRemoteItem, _, cx| {
            let blocked = this.modal.is_some() || this.preview.as_ref().is_some_and(|p| p.editing);
            if blocked {
                cx.propagate();
                return;
            }
            if !this.active_can_write() {
                return;
            }
            this.paste_clipboard_here(cx);
        }))
        .on_action(cx.listener(|this, _: &CopyToTabs, w, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.open_copy_to_modal(None, w, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleTreeView, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            let tab = this.tabs.active_mut();
            tab.view_mode = match tab.view_mode {
                crate::state::tree::BrowserViewMode::List => {
                    crate::state::tree::BrowserViewMode::Tree
                }
                crate::state::tree::BrowserViewMode::Tree => {
                    crate::state::tree::BrowserViewMode::List
                }
            };
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| this.toggle_theme(cx)))
        .on_action(cx.listener(|this, _: &ToggleTransferPanel, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.transfer_panel_open = !this.transfer_panel_open;
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &RenameSelected, w, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if !this.active_can_rename() {
                return;
            }
            if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                this.open_prompt(
                    ActiveModal::TextPrompt {
                        kind: TextPromptKind::Rename { from: entry.path },
                    },
                    "New name",
                    &entry.name,
                    w,
                    cx,
                );
            }
        }))
        .on_action(cx.listener(|this, _: &DeleteSelected, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if !this.active_can_write() {
                return;
            }
            if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                this.modal = Some(ActiveModal::ConfirmDelete {
                    is_dir: entry.is_dir(),
                    path: entry.path,
                    name: entry.name,
                });
                cx.notify();
            }
        }))
        .on_action(cx.listener(|this, _: &GoBack, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if let Some(path) = this.tabs.active_mut().browser.go_back() {
                spawn_list_dir(this, path, false, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &GoForward, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if let Some(path) = this.tabs.active_mut().browser.go_forward() {
                spawn_list_dir(this, path, false, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &SelectNext, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.tabs.active_mut().browser.move_selection(1);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &SelectPrev, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            this.tabs.active_mut().browser.move_selection(-1);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &OpenSelected, _, cx| {
            if this.modal_blocks_action(cx) {
                return;
            }
            if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                if entry.is_dir() {
                    spawn_list_dir(this, entry.path, true, cx);
                } else {
                    this.open_preview(entry, false, cx);
                }
            }
        }))
        .on_action(cx.listener(|this, _: &CloseModal, w, cx| {
            if let Some(ActiveModal::Conflict(conflict)) = this.modal.take() {
                this.resolve_conflict_modal(
                    conflict.job_id,
                    gravbay_transfer::ConflictAction::Cancel,
                    cx,
                );
                return;
            }
            if this.modal.is_some() {
                this.close_modal_and_refocus(w, cx);
            } else if this.filter_open {
                this.close_filter_bar(w, cx);
            } else if this.preview.is_some() {
                this.close_preview(cx);
                w.focus(&this.browser_focus, cx);
            }
        }))
    }
}
