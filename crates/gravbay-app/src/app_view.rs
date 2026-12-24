//! Panel rendering builders and keyboard action handlers for `GravbayApp`.

use std::collections::HashSet;

use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    div, px, Context, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Styled,
};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_context_menu::{build_entry_menu, build_pane_menu, weak_app, EntryPermMode};
use crate::app_ops::{spawn_connect, spawn_list_dir, spawn_tree_toggle};
use crate::components::file_list::render_file_list;
use crate::components::folder_tree::{render_folder_tree, FolderTreeCallbacks};
use crate::components::nav_bar::{render_nav_bar, NavBarCallbacks, NavBarProps};
use crate::components::sidebar::{render_sidebar, SidebarCallbacks};
use crate::components::tab_bar::{render_tab_bar, TabBarCallbacks};
use crate::components::toolbar::{render_toolbar, ToolbarCallbacks, ToolbarProps};
use crate::state::tree::BrowserViewMode;
use crate::state::{ActiveModal, BookmarkDraft, TextPromptKind, Toast};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn build_tab_bar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        render_tab_bar(
            p,
            self.tabs.tabs(),
            self.tabs.active_id(),
            self.sidebar_open,
            self.bookmarks.config.reduce_motion,
            TabBarCallbacks {
                on_toggle_sidebar: on_view(cx, |this, _, cx| {
                    this.sidebar_open = !this.sidebar_open;
                    cx.notify();
                }),
                on_switch: on_view_arg(cx, |this, id, _, cx| this.switch_tab(id, cx)),
                on_close: on_view_arg(cx, |this, id, _, cx| this.close_tab(id, cx)),
                on_new: on_view(cx, |this, _, cx| this.open_new_tab(cx)),
                on_toggle_theme: on_view(cx, |this, _, cx| {
                    this.toggle_theme(cx);
                }),
                on_open_palette: on_view(cx, |this, w, cx| {
                    this.open_prompt(
                        ActiveModal::CommandPalette {
                            query: String::new(),
                        },
                        "Type a command…",
                        "",
                        w,
                        cx,
                    );
                }),
            },
        )
    }

    pub(crate) fn build_nav_bar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.active();
        let host_label = tab.bookmark.as_ref().map(|b| b.name.as_str());
        let protocol = tab.bookmark.as_ref().map(|b| b.protocol);
        let can_up = tab.fs.is_some() && !tab.browser.current_path.is_root();
        render_nav_bar(
            p,
            NavBarProps {
                current_path: &tab.browser.current_path,
                host_label,
                protocol,
                can_back: tab.browser.can_go_back(),
                can_forward: tab.browser.can_go_forward(),
                can_up,
                connected: tab.fs.is_some(),
                loading: tab.browser.loading,
                reduce_motion: self.bookmarks.config.reduce_motion,
                filter: &tab.browser.filter,
            },
            NavBarCallbacks {
                on_back: on_view(cx, |this, _, cx| {
                    if let Some(path) = this.tabs.active_mut().browser.go_back() {
                        spawn_list_dir(this, path, false, cx);
                    }
                }),
                on_forward: on_view(cx, |this, _, cx| {
                    if let Some(path) = this.tabs.active_mut().browser.go_forward() {
                        spawn_list_dir(this, path, false, cx);
                    }
                }),
                on_up: on_view(cx, |this, _, cx| {
                    if let Some(parent) = this.tabs.active().browser.current_path.parent() {
                        spawn_list_dir(this, parent, true, cx);
                    }
                }),
                on_refresh: on_view(cx, |this, _, cx| {
                    let path = this.tabs.active().browser.current_path.clone();
                    spawn_list_dir(this, path, false, cx);
                }),
                on_navigate: on_view_arg(cx, |this, path, _, cx| {
                    spawn_list_dir(this, path, true, cx);
                }),
                on_copy_path: on_view(cx, |this, _, cx| {
                    this.copy_selected_path(cx);
                    cx.notify();
                }),
                on_filter: on_view(cx, |this, w, cx| {
                    this.run_palette_action("filter", w, cx);
                }),
                on_options: on_view(cx, |this, _, cx| {
                    this.toggle_row_density(cx);
                }),
            },
        )
    }

    pub(crate) fn connected_bookmark_ids(&self) -> HashSet<String> {
        self.tabs
            .tabs()
            .iter()
            .filter(|t| t.fs.is_some())
            .filter_map(|t| t.bookmark.as_ref().map(|b| b.id.clone()))
            .collect()
    }

    pub(crate) fn build_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let active_connected_id = self
            .tabs
            .active()
            .fs
            .as_ref()
            .and_then(|_| self.tabs.active().bookmark.as_ref().map(|b| b.id.as_str()));
        let connected_ids = self.connected_bookmark_ids();
        render_sidebar(
            p,
            &self.bookmarks.config.bookmarks,
            self.bookmarks.selected_id.as_deref(),
            active_connected_id,
            &connected_ids,
            SidebarCallbacks {
                on_home: on_view(cx, |this, _, cx| {
                    let tab = this.tabs.active_mut();
                    tab.fs = None;
                    tab.bookmark = None;
                    tab.browser.entries.clear();
                    tab.browser.visible_indices.clear();
                    tab.browser.selected_index = None;
                    tab.status_text = "Ready".to_string();
                    this.close_preview(cx);
                }),
                on_select: on_view_arg(cx, |this, id, _, cx| {
                    this.bookmarks.selected_id = Some(id);
                    cx.notify();
                }),
                on_connect: on_view_arg(cx, |this, id, _, cx| {
                    if let Some(bm) = this
                        .bookmarks
                        .config
                        .bookmarks
                        .iter()
                        .find(|b| b.id == id)
                        .cloned()
                    {
                        spawn_connect(this, bm, cx);
                    }
                }),
                on_connect_new_tab: on_view_arg(cx, |this, id, _, cx| {
                    if let Some(bm) = this
                        .bookmarks
                        .config
                        .bookmarks
                        .iter()
                        .find(|b| b.id == id)
                        .cloned()
                    {
                        this.open_new_tab(cx);
                        spawn_connect(this, bm, cx);
                    }
                }),
                on_new: on_view(cx, |this, w, cx| {
                    this.open_bookmark_form(BookmarkDraft::empty(), w, cx);
                }),
                on_import_ssh: on_view(cx, |this, w, cx| {
                    this.run_palette_action("import_ssh", w, cx);
                }),
                on_edit_id: on_view_arg(cx, |this, id, w, cx| {
                    if let Some(bm) = this
                        .bookmarks
                        .config
                        .bookmarks
                        .iter()
                        .find(|b| b.id == id)
                        .cloned()
                    {
                        this.bookmarks.selected_id = Some(id);
                        this.open_bookmark_form(BookmarkDraft::from_bookmark(&bm), w, cx);
                    }
                }),
                on_duplicate_id: on_view_arg(cx, |this, id: String, _, cx| {
                    match this.bookmarks.duplicate(&id) {
                        Ok(Some(_)) => this.show_toast(Toast::success("Bookmark duplicated")),
                        Ok(None) => {}
                        Err(err) => this.show_toast(Toast::error(err.to_string())),
                    }
                    cx.notify();
                }),
                on_delete_id: on_view_arg(cx, |this, id: String, _, cx| {
                    let _ = this.bookmarks.delete(&id);
                    this.show_toast(Toast::info("Bookmark removed"));
                    cx.notify();
                }),
                on_settings: on_view(cx, |this, _, cx| {
                    this.open_settings_modal(crate::state::modal::SettingsTab::General, cx);
                }),
            },
        )
    }

    pub(crate) fn build_browser_pane(
        &self,
        p: Palette,
        toolbar: impl IntoElement,
        file_list: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let connected = self.tabs.active().fs.is_some();
        let show_hidden = self.tabs.active().browser.show_hidden;
        let has_clipboard = self.clipboard.is_some();
        let weak = weak_app(cx);
        let body = if !connected {
            self.build_home_dashboard(p, cx).into_any_element()
        } else {
            file_list.into_any_element()
        };
        let pane = div()
            .id("browser-drop-zone")
            .key_context("FileBrowser")
            .track_focus(&self.browser_focus)
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .border_2()
            .border_color(gpui_kit::rgba(0x00000000))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(p.accent))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.handle_external_drop(paths, cx);
            }));
        if connected {
            pane.context_menu(move |menu, _, _| {
                build_pane_menu(p, menu, connected, show_hidden, has_clipboard, weak.clone())
            })
            .child(toolbar)
            .child(body)
            .into_any_element()
        } else {
            pane.child(body).into_any_element()
        }
    }

    pub(crate) fn build_toolbar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.active();
        let selected = tab.browser.selected_entry();
        let can_edit = selected.is_some_and(|e| !e.is_dir());
        let perm_mode = tab_perm_mode(tab.fs.as_deref());
        let supports_chmod = !matches!(perm_mode, EntryPermMode::Unsupported(_));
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
                supports_chmod,
                perm_tooltip,
                show_hidden: tab.browser.show_hidden,
                compact_rows,
                tree_view: tab.view_mode == BrowserViewMode::Tree,
                queue_open: self.transfer_panel_open,
                active_transfers: self.transfer_snapshot.summary.active_count,
                reduce_motion: self.bookmarks.config.reduce_motion,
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

    pub(crate) fn build_file_list(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs.active();
        let row_height = match self.bookmarks.config.row_density {
            gravbay_core::RowDensity::Compact => 28.0,
            gravbay_core::RowDensity::Comfortable => 36.0,
        };
        let perm_mode = tab_perm_mode(tab.fs.as_deref());
        let has_clipboard = self.clipboard.is_some();
        let reduce_motion = self.bookmarks.config.reduce_motion;
        let preview_open = self.preview.is_some();
        let preview_expanded = self.preview.as_ref().is_some_and(|pv| pv.expanded);
        let weak = weak_app(cx);
        if tab.fs.is_some() && tab.view_mode == BrowserViewMode::Tree {
            let rows = tab.tree.flatten_visible(
                &tab.browser.entries,
                tab.browser.show_hidden,
                &tab.browser.filter,
            );
            let selected_path = tab.browser.selected_entry().map(|e| &e.path);
            return render_folder_tree(
                p,
                rows,
                selected_path,
                row_height,
                tab.browser.loading,
                reduce_motion,
                FolderTreeCallbacks {
                    on_toggle_expand: on_view_arg(cx, |this, path, _, cx| {
                        spawn_tree_toggle(this, path, cx);
                    }),
                    on_select: on_view_arg(cx, |this, entry: gravbay_core::RemoteEntry, w, cx| {
                        w.focus(&this.browser_focus, cx);
                        this.tabs.active_mut().browser.select_entry(entry);
                        cx.notify();
                    }),
                    on_open: on_view_arg(cx, |this, entry: gravbay_core::RemoteEntry, _, cx| {
                        if !entry.is_dir() {
                            this.open_preview(entry, false, cx);
                        }
                    }),
                    on_context_menu: Box::new(move |menu, entry| {
                        build_entry_menu(p, menu, entry, perm_mode, has_clipboard, weak.clone())
                    }),
                },
            )
            .into_any_element();
        }
        render_file_list(
            p,
            &tab.browser,
            tab.fs.is_some(),
            row_height,
            preview_open,
            preview_expanded,
            reduce_motion,
            on_view_arg(cx, |this, col, _, cx| {
                this.tabs.active_mut().browser.toggle_sort(col);
                cx.notify();
            }),
            on_view_arg(cx, |this, idx, w, cx| {
                w.focus(&this.browser_focus, cx);
                this.tabs.active_mut().browser.select_visible_index(idx);
                cx.notify();
            }),
            on_view_arg(cx, |this, idx: usize, _, cx| {
                let entry = {
                    let b = &this.tabs.active().browser;
                    b.visible_indices
                        .get(idx)
                        .and_then(|&raw| b.entries.get(raw))
                        .cloned()
                };
                if let Some(entry) = entry {
                    if entry.is_dir() {
                        spawn_list_dir(this, entry.path, true, cx);
                    } else {
                        this.open_preview(entry, false, cx);
                    }
                }
            }),
            move |menu, _idx, entry| {
                build_entry_menu(p, menu, entry, perm_mode, has_clipboard, weak.clone())
            },
        )
        .into_any_element()
    }
}

fn tab_perm_mode(fs: Option<&dyn gravbay_core::RemoteFs>) -> EntryPermMode {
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
