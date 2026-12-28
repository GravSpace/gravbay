//! Gravbay desktop application entrypoint.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod app_actions;
mod app_batch_rename;
mod app_bookmark_backup;
mod app_bookmark_modal;
mod app_chmod_modal;
mod app_clipboard;
mod app_context_menu;
mod app_context_menu_pane;
mod app_copy_modal;
mod app_copy_picker;
mod app_dashboard;
mod app_dual_pane;
mod app_dual_pane_ops;
mod app_filter;
mod app_folder_dl;
mod app_folder_sync;
mod app_gdrive_auth;
mod app_health;
mod app_info_modal;
mod app_modals;
mod app_ops;
mod app_pinned;
mod app_pool_quick;
mod app_pools;
mod app_pools_connect;
mod app_preview;
mod app_settings;
mod app_sidebar;
mod app_ssh_term;
mod app_tabs;
mod app_telegram_access;
mod app_telegram_auth;
mod app_text_diff;
mod app_toolbar;
mod app_transfer_panel;
mod app_transfers;
mod app_update;
mod app_verify;
mod app_view;
mod components;
mod folder_sync_walk;
mod icons;
mod keyring_store;
mod motion;
mod notify_os;
mod ops;
mod palette_actions;
mod preview_convert;
mod preview_format;
mod preview_format_extra;
mod reconnect;
mod remote_edit;
mod runtime;
mod state;
mod text_diff;
mod theme;
mod updater;

use anyhow::Result;
use gpui_kit::{px, size, AppContext, Bounds, TaskExt, WindowBounds, WindowOptions};
use tracing_subscriber::EnvFilter;

use crate::app::GravbayApp;
use crate::icons::GravbayAssets;

fn main() -> Result<()> {
    init_local_logging();
    let tokio_rt = runtime::TokioRuntime::start()?;

    gpui_kit::application()
        .with_assets(GravbayAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.bind_keys(actions::default_keybindings());
            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui_kit::TitlebarOptions {
                    title: Some("Gravbay".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(840.0), px(540.0))),
                ..Default::default()
            };
            let runtime = tokio_rt.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| GravbayApp::new(runtime, window, cx))
            })
            .detach_and_log_err(cx);
        });

    Ok(())
}

const UPSTREAM_FONT_PROBE: &[u8] = b"gpui-kit-font-that-is-not-installed";
const FILTER_STACK_CAP: usize = 512;

/// Buffers a single tracing event on the stack and drops only `gpui-component`'s
/// intentional startup missing-font sentinel probe, avoiding heap allocation per event.
struct FilteredStderr {
    buf: [u8; FILTER_STACK_CAP],
    len: usize,
    passthru: bool,
}

impl FilteredStderr {
    const fn new() -> Self {
        Self {
            buf: [0; FILTER_STACK_CAP],
            len: 0,
            passthru: false,
        }
    }

    fn contains_probe(bytes: &[u8]) -> bool {
        bytes
            .windows(UPSTREAM_FONT_PROBE.len())
            .any(|w| w == UPSTREAM_FONT_PROBE)
    }
}

impl std::io::Write for FilteredStderr {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.passthru {
            return std::io::stderr().write(buf);
        }
        if self.len + buf.len() <= FILTER_STACK_CAP {
            self.buf[self.len..self.len + buf.len()].copy_from_slice(buf);
            self.len += buf.len();
            return Ok(buf.len());
        }
        self.passthru = true;
        let mut stderr = std::io::stderr();
        if self.len > 0 {
            stderr.write_all(&self.buf[..self.len])?;
            self.len = 0;
        }
        stderr.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for FilteredStderr {
    fn drop(&mut self) {
        if self.passthru || self.len == 0 {
            return;
        }
        let slice = &self.buf[..self.len];
        if Self::contains_probe(slice) {
            return;
        }
        let _ = std::io::Write::write_all(&mut std::io::stderr(), slice);
    }
}

fn init_local_logging() {
    // Local stderr logging only; Gravbay sends zero telemetry or remote logs.
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(FilteredStderr::new)
        .try_init();
}
