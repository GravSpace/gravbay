//! Sidebar panel builder for `GravbayApp` (extracted from `app_view.rs`).

use gpui_kit::{Context, IntoElement};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::spawn_connect;
use crate::components::sidebar::{render_sidebar, SidebarCallbacks, SidebarProps};
use crate::components::sidebar_helpers::SidebarCollapseState;
use crate::components::sidebar_pools::{render_sidebar_pools, SidebarPoolsCallbacks};
use crate::state::pool::PoolModalTab;
use crate::state::{BookmarkDraft, Toast};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn build_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let home_active = self.tabs.active().fs.is_none();
        let conn_states = self.tabs.bookmark_conn_states();
        let active_pool_id = self
            .tabs
            .active()
            .bookmark
            .as_ref()
            .and_then(|b| b.id.strip_prefix("pool:"));
        let pools_section = render_sidebar_pools(
            p,
            &self.bookmarks.config.pools,
            active_pool_id,
            self.bookmarks.config.pool_encryption.mode.is_enabled(),
            SidebarPoolsCallbacks {
                on_new_pool: on_view(cx, |this, w, cx| {
                    this.open_pool_modal(None, PoolModalTab::Members, w, cx);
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
                        this.open_pool_modal(Some(&pool), PoolModalTab::Members, w, cx);
                    }
                }),
            },
        )
        .into_any_element();
        render_sidebar(
            p,
            SidebarProps {
                bookmarks: &self.bookmarks.config.bookmarks,
                selected_id: self.bookmarks.selected_id.as_deref(),
                home_active,
                collapse: SidebarCollapseState {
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
                on_encrypt_pool_id: on_view_arg(cx, |this, id: String, _, cx| {
                    this.encrypt_bookmark_via_pool(&id, cx);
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
}
