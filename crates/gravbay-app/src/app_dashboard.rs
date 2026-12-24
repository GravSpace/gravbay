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
        let connected_ids = self.connected_bookmark_ids();
        render_home_dashboard(
            p,
            DashboardStats {
                bookmarks: &self.bookmarks.config.bookmarks,
                tabs: self.tabs.tabs(),
                connected_ids: &connected_ids,
                active_transfers: self.transfer_snapshot.summary.active_count,
                queued_transfers: self.transfer_snapshot.summary.queued_count,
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
