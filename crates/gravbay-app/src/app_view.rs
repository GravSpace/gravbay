//! Panel rendering builders and keyboard action handlers for `GravbayApp`.

use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    div, px, Context, ExternalPaths, InteractiveElement, IntoElement, ParentElement, Styled,
};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_context_menu::{build_entry_menu, build_pane_menu, weak_app, MenuCaps};
use crate::app_ops::{spawn_list_dir, spawn_tree_toggle};
use crate::app_toolbar::tab_perm_mode;
use crate::components::file_list::render_file_list;
use crate::components::folder_tree::{render_folder_tree, FolderTreeCallbacks};
use crate::components::nav_bar::{render_nav_bar, NavBarCallbacks, NavBarProps};
use crate::components::tab_bar::{render_tab_bar, TabBarCallbacks};
use crate::state::tree::BrowserViewMode;
use crate::state::ActiveModal;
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

    pub(crate) fn build_browser_pane(
        &self,
        p: Palette,
        toolbar: impl IntoElement,
        file_list: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let connected = self.tabs.active().fs.is_some();
        let show_hidden = self.tabs.active().browser.show_hidden;
        let caps = tab_menu_caps(
            self.clipboard.is_some(),
            self.tabs.active().fs.as_deref(),
            self.tabs.active().bookmark.as_ref().is_some_and(|b| b.read_only),
        );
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
        let caps = tab_menu_caps(
            has_clipboard,
            tab.fs.as_deref(),
            tab.bookmark.as_ref().is_some_and(|b| b.read_only),
        );
        let cur_path = tab.browser.current_path.clone();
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
                        build_entry_menu(
                            p,
                            menu,
                            entry,
                            cur_path.clone(),
                            perm_mode,
                            caps,
                            weak.clone(),
                        )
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
                build_entry_menu(
                    p,
                    menu,
                    entry,
                    cur_path.clone(),
                    perm_mode,
                    caps,
                    weak.clone(),
                )
            },
        )
        .into_any_element()
    }
}

fn tab_menu_caps(
    has_clipboard: bool,
    fs: Option<&dyn gravbay_core::RemoteFs>,
    read_only: bool,
) -> MenuCaps {
    let (supports_write, supports_rename, supports_presign, is_sftp) =
        fs.map_or((false, false, false, false), |f| {
            let c = f.capabilities();
            (
                !read_only && c.supports_write,
                !read_only && c.supports_rename,
                c.supports_object_acl,
                f.protocol_name() == "SFTP",
            )
        });
    MenuCaps {
        has_clipboard,
        supports_write,
        supports_rename,
        supports_presign,
        is_sftp,
    }
}
