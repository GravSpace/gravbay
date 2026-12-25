//! Background update checking, downloading, and modal actions for `GravbayApp`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AnyElement, Context, IntoElement};
use gravbay_core::CoreError;

use crate::app::{on_view, GravbayApp};
use crate::components::update_modal::{render_update_modal, UpdateModalCallbacks};
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;
use crate::updater::{
    check_for_update, download_update, open_target, UpdateDraft, CURRENT_VERSION, DEFAULT_REPO,
};

impl GravbayApp {
    /// Quietly check GitHub Releases shortly after startup when enabled in config.
    pub(crate) fn spawn_startup_update_check(&self, cx: &mut Context<Self>) {
        if !self.bookmarks.config.auto_check_updates {
            return;
        }
        let rt = self.runtime.handle().clone();
        let skipped = self.bookmarks.config.skipped_update_version.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    check_for_update(CURRENT_VERSION, DEFAULT_REPO).await
                })
                .await;
            let Ok(Ok(Some(info))) = res else {
                return;
            };
            if skipped.as_deref() == Some(info.version.as_str()) {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                let ver = info.version.clone();
                app.available_update = Some(info);
                app.show_toast(Toast::info(format!("Gravbay v{ver} is available")));
                cx.notify();
            });
        })
        .detach();
    }

    /// Trigger a user-initiated update check and open the modal if a newer release exists.
    pub(crate) fn check_updates_manual(&mut self, cx: &mut Context<Self>) {
        if self.checking_update {
            return;
        }
        self.checking_update = true;
        self.show_toast(Toast::info("Checking for updates…"));
        cx.notify();
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(check_for_update(CURRENT_VERSION, DEFAULT_REPO))
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                app.checking_update = false;
                match res {
                    Ok(Some(info)) => {
                        app.available_update = Some(info.clone());
                        app.modal = Some(ActiveModal::Update(UpdateDraft::from_info(info)));
                    }
                    Ok(None) => {
                        app.available_update = None;
                        app.show_toast(Toast::success(format!(
                            "You are on the latest version (v{CURRENT_VERSION})"
                        )));
                    }
                    Err(err) => app.show_toast(Toast::error(err.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Open the update dialog for an already discovered release.
    pub(crate) fn open_update_modal(&mut self, cx: &mut Context<Self>) {
        if let Some(info) = self.available_update.clone() {
            self.modal = Some(ActiveModal::Update(UpdateDraft::from_info(info)));
            cx.notify();
        } else {
            self.check_updates_manual(cx);
        }
    }

    pub(crate) fn render_update_modal_view(
        &self,
        p: Palette,
        draft: &UpdateDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        render_update_modal(
            p,
            draft,
            self.update_speed_bps,
            self.bookmarks.config.reduce_motion,
            UpdateModalCallbacks {
                on_download: on_view(cx, |this, _, cx| this.start_update_download(cx)),
                on_open_installer: on_view(cx, |this, _, cx| {
                    let path = match this.modal.as_ref() {
                        Some(ActiveModal::Update(d)) => d.ready_path.clone(),
                        _ => None,
                    };
                    if let Some(p) = path {
                        match open_target(&p) {
                            Ok(()) => {
                                this.show_toast(Toast::success("Opened update installer"));
                                this.modal = None;
                            }
                            Err(err) => this.show_toast(Toast::error(err.to_string())),
                        }
                        cx.notify();
                    }
                }),
                on_open_release_page: on_view(cx, |this, _, _| {
                    let url = match this.modal.as_ref() {
                        Some(ActiveModal::Update(d)) => Some(d.info.html_url.clone()),
                        _ => None,
                    };
                    if let Some(u) = url {
                        let _ = open::that(u);
                    }
                }),
                on_skip: on_view(cx, |this, _, cx| {
                    if let Some(ActiveModal::Update(d)) = this.modal.take() {
                        let ver = d.info.version;
                        this.bookmarks.config.skipped_update_version = Some(ver.clone());
                        let _ = this.bookmarks.save();
                        this.available_update = None;
                        this.show_toast(Toast::info(format!("Skipped v{ver}")));
                        cx.notify();
                    }
                }),
                on_close: on_view(cx, |this, w, cx| this.close_modal_and_refocus(w, cx)),
            },
        )
        .into_any_element()
    }

    fn start_update_download(&mut self, cx: &mut Context<Self>) {
        let info = match self.modal.as_mut() {
            Some(ActiveModal::Update(d)) if !d.downloading => {
                d.downloading = true;
                d.error = None;
                d.downloaded_bytes = 0;
                d.info.clone()
            }
            _ => return,
        };
        self.update_speed_bps = 0;
        cx.notify();

        let done = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(info.asset.as_ref().map_or(0, |a| a.size)));
        let done_bg = Arc::clone(&done);
        let total_bg = Arc::clone(&total);
        let rt = self.runtime.handle().clone();

        let handle = rt.spawn(async move {
            download_update(&info, move |rx, tot| {
                done_bg.store(rx, Ordering::Relaxed);
                if tot > 0 {
                    total_bg.store(tot, Ordering::Relaxed);
                }
            })
            .await
        });

        let rt_poll = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let mut last_rx = 0u64;
            let mut last_tick = Instant::now();
            let mut ema_bps = 0.0f64;
            while !handle.is_finished() {
                let _ = rt_poll
                    .spawn(async {
                        tokio::time::sleep(Duration::from_millis(120)).await;
                    })
                    .await;
                let rx = done.load(Ordering::Relaxed);
                let tot = total.load(Ordering::Relaxed);
                let now = Instant::now();
                let dt = now.duration_since(last_tick).as_secs_f64();
                if dt > 0.0 && rx >= last_rx {
                    let inst = (rx - last_rx) as f64 / dt;
                    ema_bps = if ema_bps == 0.0 {
                        inst
                    } else {
                        ema_bps * 0.65 + inst * 0.35
                    };
                }
                last_rx = rx;
                last_tick = now;
                let speed = ema_bps.round() as u64;
                let ok = this.update(cx, |app, cx| {
                    app.update_speed_bps = speed;
                    if let Some(ActiveModal::Update(d)) = app.modal.as_mut() {
                        d.downloaded_bytes = rx;
                        if tot > 0 {
                            d.total_bytes = tot;
                        }
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    return;
                }
            }
            let res = handle
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                app.update_speed_bps = 0;
                if let Some(ActiveModal::Update(d)) = app.modal.as_mut() {
                    d.downloading = false;
                    match res {
                        Ok((path, verified)) => {
                            d.downloaded_bytes = d.total_bytes;
                            d.ready_path = Some(path);
                            d.verified_sha256 = verified;
                            app.show_toast(Toast::success("Update downloaded and ready"));
                        }
                        Err(err) => d.error = Some(err.to_string()),
                    }
                } else {
                    match res {
                        Ok((path, _)) => app.show_toast(Toast::success(format!(
                            "Update downloaded: {}",
                            path.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("installer")
                        ))),
                        Err(err) => app.show_toast(Toast::error(err.to_string())),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
