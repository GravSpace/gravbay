//! Home dashboard view builder wired to `GravbayApp` callbacks.

use gpui_kit::{Context, IntoElement};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::spawn_connect;
use crate::components::home_dashboard::{
    render_home_dashboard, DashboardCallbacks, DashboardStats,
};
use crate::state::BookmarkDraft;
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn build_home_dashboard(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let conn_states = self.tabs.bookmark_conn_states();
        render_home_dashboard(
            p,
            DashboardStats {
                bookmarks: &self.bookmarks.config.bookmarks,
                pools: &self.bookmarks.config.pools,
                pool_group_encrypted: self.bookmarks.config.pool_encryption.mode.is_enabled(),
                tabs: self.tabs.tabs(),
                conn_states: &conn_states,
                active_transfers: self.transfer_snapshot.summary.active_count,
                queued_transfers: self.transfer_snapshot.summary.queued_count,
                sidebar_open: self.sidebar_open,
            },
            DashboardCallbacks {
                on_new_bookmark: on_view(cx, |this, w, cx| {
                    this.open_bookmark_form(BookmarkDraft::empty(), w, cx);
                }),
                on_import_ssh: on_view(cx, |this, w, cx| {
                    this.run_palette_action("import_ssh", w, cx);
                }),
                on_open_queue: on_view(cx, |this, _, cx| {
                    this.transfer_panel_open = true;
                    cx.notify();
                }),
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
                on_connect: on_view_arg(cx, |this, id: String, _, cx| {
                    this.focus_or_connect_bookmark(&id, cx);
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
                on_edit: on_view_arg(cx, |this, id, w, cx| {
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
                on_switch_tab: on_view_arg(cx, |this, id, _, cx| {
                    this.switch_tab(id, cx);
                }),
            },
        )
    }
}
