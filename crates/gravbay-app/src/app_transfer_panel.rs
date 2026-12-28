//! Transfer drawer view builder extracted from `app.rs` for file-size hygiene.

use gpui_kit::{div, Context, IntoElement, ParentElement, Styled};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::components::transfer_filter::next_bandwidth_preset;
use crate::components::transfer_panel::{render_transfer_panel, TransferPanelCallbacks};
use crate::motion::animate_fade_slide;
use crate::state::Toast;
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn build_transfer_panel(
        &self,
        p: Palette,
        reduce: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.transfer_panel_open.then(|| {
            let panel = render_transfer_panel(
                p,
                &self.transfer_snapshot,
                self.transfer_filter,
                self.bookmarks.config.max_bandwidth_kbps,
                reduce,
                TransferPanelCallbacks {
                    on_pause: on_view_arg(cx, |this, id, _, cx| {
                        this.transfer_queue.pause(id);
                        cx.notify();
                    }),
                    on_resume: on_view_arg(cx, |this, id, _, cx| {
                        this.transfer_queue.resume(id);
                        cx.notify();
                    }),
                    on_retry: on_view_arg(cx, |this, id, _, cx| {
                        this.transfer_queue.retry(id);
                        cx.notify();
                    }),
                    on_retry_failed: on_view(cx, |this, _, cx| {
                        let count = this.transfer_queue.retry_failed();
                        if count > 0 {
                            this.show_toast(Toast::info(format!("Retrying {count} failed job(s)")));
                        }
                        cx.notify();
                    }),
                    on_cancel: on_view_arg(cx, |this, id, _, cx| {
                        this.transfer_queue.cancel(id);
                        cx.notify();
                    }),
                    on_clear: on_view(cx, |this, _, cx| {
                        this.transfer_queue.clear_completed();
                        cx.notify();
                    }),
                    on_clear_failed: on_view(cx, |this, _, cx| {
                        this.transfer_queue.clear_failed();
                        cx.notify();
                    }),
                    on_remove: on_view_arg(cx, |this, id, _, cx| {
                        this.transfer_queue.remove_job(id);
                        cx.notify();
                    }),
                    on_filter: on_view_arg(cx, |this, filter, _, cx| {
                        this.transfer_filter = filter;
                        cx.notify();
                    }),
                    on_cycle_bandwidth: on_view(cx, |this, _, cx| {
                        let next = next_bandwidth_preset(this.bookmarks.config.max_bandwidth_kbps);
                        this.set_bandwidth_limit_kbps(next, cx);
                    }),
                    on_collapse: on_view(cx, |this, _, cx| {
                        this.transfer_panel_open = false;
                        cx.notify();
                    }),
                },
            );
            animate_fade_slide(
                div().w_full().child(panel),
                "transfer-drawer",
                160,
                8.0,
                reduce,
            )
        })
    }

    pub(crate) fn set_bandwidth_limit_kbps(
        &mut self,
        limit_kbps: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let normalized = limit_kbps.filter(|v| *v > 0);
        self.bookmarks.config.max_bandwidth_kbps = normalized;
        self.transfer_queue.set_bandwidth_limit_kbps(normalized);
        let _ = self.bookmarks.save();
        cx.notify();
    }
}
