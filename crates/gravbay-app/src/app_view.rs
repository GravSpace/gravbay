//! Panel rendering builders and keyboard action handlers for `GravbayApp`.

use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    div, px, Context, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Styled,
};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_context_menu::{
    build_entry_menu, build_pane_menu, weak_app, EntryPermMode, MenuCaps,
};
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
        let is_pool = tab
            .bookmark
            .as_ref()
            .is_some_and(|b| b.id.starts_with("pool:"));
        let can_up = tab.fs.is_some() && !tab.browser.current_path.is_root();
        render_nav_bar(
            p,
            NavBarProps {
                current_path: &tab.browser.current_path,
                host_label,
                protocol,
                is_pool,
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

    pub(crate) fn build_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let home_active = self.tabs.active().fs.is_none();
        let conn_states = self.tabs.bookmark_conn_states();
        let active_pool_id = self
            .tabs
            .active()
            .bookmark
            .as_ref()
            .and_then(|b| b.id.strip_prefix("pool:"));
        let pools_section = crate::components::sidebar_pools::render_sidebar_pools(
            p,
            &self.bookmarks.config.pools,
            active_pool_id,
            self.bookmarks.config.pool_encryption.mode.is_enabled(),
            crate::components::sidebar_pools::SidebarPoolsCallbacks {
                on_new_pool: on_view(cx, |this, w, cx| {
                    this.open_pool_modal(None, crate::state::pool::PoolModalTab::Members, w, cx);
                }),
                on_open_pool: on_view_arg(cx, |this, id: String, _, cx| {
                    this.open_pool_session(&id, cx);
                }),
                on_edit_pool: on_view_arg(cx, |this, id: String, w, cx| {
                    let existing = this
                        .bookmarks
                        .config
                        .pools
                        .iter()
                        .find(|p| p.id == id)
                        .cloned();
                    if let Some(pool) = existing {
                        this.open_pool_modal(
                            Some(&pool),
                            crate::state::pool::PoolModalTab::Members,
                            w,
                            cx,
                        );
                    }
                }),
            },
        )
        .into_any_element();
        render_sidebar(
            p,
            crate::components::sidebar::SidebarProps {
                bookmarks: &self.bookmarks.config.bookmarks,
                selected_id: self.bookmarks.selected_id.as_deref(),
                home_active,
                collapse: crate::components::sidebar_helpers::SidebarCollapseState {
                    pinned_collapsed: self.pinned_collapsed,
                    collapsed_groups: &self.collapsed_groups,
                },
                conn_states: &conn_states,
            },
            pools_section,
            SidebarCallbacks {
                on_home: on_view(cx, |this, _, cx| {
                    let prev_fs = {
                        let tab = this.tabs.active_mut();
                        tab.bookmark = None;
                        tab.session_lost = false;
                        tab.browser.clear();
                        tab.status_text = "Ready".to_string();
                        tab.fs.take()
                    };
                    if let Some(fs) = prev_fs {
                        this.runtime.handle().spawn(async move {
                            let _ = fs.close().await;
                        });
                    }
                    this.sync_queue_session();
                    this.close_preview(cx);
                }),
                on_toggle_pinned: on_view(cx, |this, _, cx| {
                    this.pinned_collapsed = !this.pinned_collapsed;
                    cx.notify();
                }),
                on_toggle_group: on_view_arg(cx, |this, group: String, _, cx| {
                    if !this.collapsed_groups.remove(&group) {
                        this.collapsed_groups.insert(group);
                    }
                    cx.notify();
                }),
                on_select: on_view_arg(cx, |this, id, _, cx| {
                    this.bookmarks.selected_id = Some(id);
                    cx.notify();
                }),
                on_connect: on_view_arg(cx, |this, id: String, _, cx| {
                    this.focus_or_connect_bookmark(&id, cx);
                }),
                on_reconnect: on_view_arg(cx, |this, id: String, _, cx| {
                    this.focus_or_connect_bookmark(&id, cx);
                }),
                on_disconnect: on_view_arg(cx, |this, id: String, _, cx| {
                    this.disconnect_bookmark(&id, cx);
                }),
                on_manage_access: on_view_arg(cx, |this, id: String, w, cx| {
                    this.open_telegram_access_for_bookmark(&id, w, cx);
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
        let caps = tab_menu_caps(self.clipboard.is_some(), self.tabs.active().fs.as_deref());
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
                build_pane_menu(p, menu, connected, show_hidden, caps, weak.clone())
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
        let supports_write = tab
            .fs
            .as_ref()
            .is_some_and(|fs| fs.capabilities().supports_write);
        let supports_rename = tab
            .fs
            .as_ref()
            .is_some_and(|fs| fs.capabilities().supports_rename);
        let perm_mode = tab_perm_mode(tab.fs.as_deref());
        let access = tab.fs.as_ref().and_then(|fs| fs.access_summary());
        let access_role_label = access.as_ref().map(|a| a.role_label.clone());
        let can_open_access = access.is_some_and(|a| !a.is_saved_messages);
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

    pub(crate) fn build_file_list(
        &mut self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let row_height = match self.bookmarks.config.row_density {
            gravbay_core::RowDensity::Compact => 28.0,
            gravbay_core::RowDensity::Comfortable => 36.0,
        };
        let has_clipboard = self.clipboard.is_some();
        let reduce_motion = self.bookmarks.config.reduce_motion;
        let preview_open = self.preview.is_some();
        let preview_expanded = self.preview.as_ref().is_some_and(|pv| pv.expanded);
        let weak = weak_app(cx);
        let tab = self.tabs.active_mut();
        let perm_mode = tab_perm_mode(tab.fs.as_deref());
        let caps = tab_menu_caps(has_clipboard, tab.fs.as_deref());
        if tab.fs.is_some() && tab.view_mode == BrowserViewMode::Tree {
            let rows = tab.tree.flatten_visible_cached(
                &tab.browser.entries,
                tab.browser.entries_rev,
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
                        build_entry_menu(p, menu, entry, perm_mode, caps, weak.clone())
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
                build_entry_menu(p, menu, entry, perm_mode, caps, weak.clone())
            },
        )
        .into_any_element()
    }
}

fn tab_menu_caps(has_clipboard: bool, fs: Option<&dyn gravbay_core::RemoteFs>) -> MenuCaps {
    let (supports_write, supports_rename) = fs.map_or((false, false), |f| {
        let c = f.capabilities();
        (c.supports_write, c.supports_rename)
    });
    MenuCaps { has_clipboard, supports_write, supports_rename }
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
