//! Browser toolbar builder and permission mode helper (extracted from `app_view.rs`).

use gpui_kit::{Context, IntoElement};

use crate::app::{on_view, GravbayApp};
use crate::app_context_menu::EntryPermMode;
use crate::components::toolbar::{render_toolbar, ToolbarCallbacks, ToolbarProps};
use crate::state::tree::BrowserViewMode;
use crate::state::{ActiveModal, BookmarkDraft, TextPromptKind};
use crate::theme::Palette;

pub(crate) fn tab_perm_mode(fs: Option<&dyn gravbay_core::RemoteFs>) -> EntryPermMode {
    let Some(fs) = fs else {
        return EntryPermMode::Unsupported("offline");
    };
    let caps = fs.capabilities();
    if caps.supports_chmod {
        EntryPermMode::Posix
    } else if caps.supports_object_acl {
        EntryPermMode::S3Acl
    } else {
        EntryPermMode::Unsupported(fs.protocol_name())
    }
}

impl GravbayApp {
    pub(crate) fn build_toolbar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.active();
        let selected = tab.browser.selected_entry();
        let can_edit = selected.is_some_and(|e| !e.is_dir());
        let bm_read_only = tab.bookmark.as_ref().is_some_and(|b| b.read_only);
        let supports_write = !bm_read_only
            && tab
                .fs
                .as_ref()
                .is_some_and(|fs| fs.capabilities().supports_write);
        let supports_rename = !bm_read_only
            && tab
                .fs
                .as_ref()
                .is_some_and(|fs| fs.capabilities().supports_rename);
        let perm_mode = tab_perm_mode(tab.fs.as_deref());
        let access = tab.fs.as_ref().and_then(|fs| fs.access_summary());
        let access_role_label = match (
            tab.bookmark
                .as_ref()
                .and_then(|b| b.env_tag.as_deref())
                .filter(|s| !s.trim().is_empty()),
            bm_read_only,
            access.as_ref().map(|a| a.role_label.clone()),
        ) {
            (Some(env), true, _) => Some(format!("{} · Read-only", env.to_uppercase())),
            (None, true, _) => Some("Read-only".to_string()),
            (Some(env), false, Some(role)) => Some(format!("{} · {role}", env.to_uppercase())),
            (Some(env), false, None) => Some(env.to_uppercase()),
            (None, false, role) => role,
        };
        let can_open_access = access.is_some_and(|a| !a.is_saved_messages);
        let supports_chmod = supports_write && !matches!(perm_mode, EntryPermMode::Unsupported(_));
        let perm_tooltip = match perm_mode {
            EntryPermMode::Posix => "Permissions (chmod)",
            EntryPermMode::S3Acl => "Object access (ACL)",
            EntryPermMode::Unsupported(_) => "Permissions not supported on this protocol",
        };
        let compact_rows = matches!(
            self.bookmarks.config.row_density,
            gravbay_core::RowDensity::Compact
        );
        render_toolbar(
            p,
            ToolbarProps {
                connected: tab.fs.is_some(),
                has_selection: selected.is_some(),
                has_clipboard: self.clipboard.is_some(),
                can_edit,
                supports_write,
                supports_rename,
                supports_chmod,
                perm_tooltip,
                access_role_label,
                can_open_access,
                show_hidden: tab.browser.show_hidden,
                compact_rows,
                tree_view: tab.view_mode == BrowserViewMode::Tree,
                queue_open: self.transfer_panel_open,
                active_transfers: self.transfer_snapshot.summary.active_count,
            },
            ToolbarCallbacks {
                on_new_folder: on_view(cx, |this, w, cx| {
                    this.open_prompt(
                        ActiveModal::TextPrompt {
                            kind: TextPromptKind::NewFolder,
                        },
                        "Folder name",
                        "",
                        w,
                        cx,
                    );
                }),
                on_new_bookmark: on_view(cx, |this, w, cx| {
                    this.open_bookmark_form(BookmarkDraft::empty(), w, cx);
                }),
                on_upload: on_view(cx, |this, _, cx| this.prompt_upload_files(cx)),
                on_download: on_view(cx, |this, _, cx| this.prompt_download_selected(cx)),
                on_edit: on_view(cx, |this, _, cx| {
                    if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                        if !entry.is_dir() {
                            this.open_preview(entry, true, cx);
                        }
                    }
                }),
                on_rename: on_view(cx, |this, w, cx| {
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
                }),
                on_chmod: on_view(cx, |this, w, cx| {
                    if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                        this.open_chmod_modal(entry, w, cx);
                    }
                }),
                on_copy: on_view(cx, |this, _, cx| {
                    this.copy_selected_to_clipboard(cx);
                }),
                on_paste: on_view(cx, |this, _, cx| {
                    this.paste_clipboard_here(cx);
                }),
                on_copy_to_tabs: on_view(cx, |this, w, cx| {
                    this.open_copy_to_modal(None, w, cx);
                }),
                on_delete: on_view(cx, |this, _, cx| {
                    if let Some(entry) = this.tabs.active().browser.selected_entry().cloned() {
                        this.modal = Some(ActiveModal::ConfirmDelete {
                            is_dir: entry.is_dir(),
                            path: entry.path,
                            name: entry.name,
                        });
                        cx.notify();
                    }
                }),
                on_open_access: on_view(cx, |this, w, cx| this.open_telegram_access_active(w, cx)),
                on_toggle_hidden: on_view(cx, |this, _, cx| {
                    this.tabs.active_mut().browser.toggle_hidden();
                    cx.notify();
                }),
                on_toggle_sort: on_view(cx, |this, _, cx| {
                    let col = this.tabs.active().browser.sort_column;
                    this.tabs.active_mut().browser.toggle_sort(col);
                    cx.notify();
                }),
                on_toggle_density: on_view(cx, |this, _, cx| this.toggle_row_density(cx)),
                on_toggle_view_mode: on_view(cx, |this, _, cx| {
                    let tab = this.tabs.active_mut();
                    tab.view_mode = match tab.view_mode {
                        BrowserViewMode::List => BrowserViewMode::Tree,
                        BrowserViewMode::Tree => BrowserViewMode::List,
                    };
                    cx.notify();
                }),
                on_toggle_queue: on_view(cx, |this, _, cx| {
                    this.transfer_panel_open = !this.transfer_panel_open;
                    cx.notify();
                }),
            },
        )
    }
}
