//! Gravbay desktop application entrypoint.

mod actions;
mod app;
mod app_actions;
mod app_bookmark_modal;
mod app_chmod_modal;
mod app_clipboard;
mod app_context_menu;
mod app_copy_modal;
mod app_copy_picker;
mod app_dashboard;
mod app_folder_dl;
mod app_info_modal;
mod app_modals;
mod app_ops;
mod app_preview;
mod app_settings;
mod app_tabs;
mod app_transfers;
mod app_update;
mod app_view;
mod components;
mod icons;
mod keyring_store;
mod motion;
mod ops;
mod preview_convert;
mod remote_edit;
mod runtime;
mod state;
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

const UPSTREAM_FONT_PROBE: &str = "gpui-kit-font-that-is-not-installed";

/// Buffers a single tracing event and drops only `gpui-component`'s intentional
/// startup missing-font sentinel probe, keeping every real font warning visible.
struct FilteredStderr(Vec<u8>);

impl std::io::Write for FilteredStderr {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for FilteredStderr {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        if String::from_utf8_lossy(&self.0).contains(UPSTREAM_FONT_PROBE) {
            return;
        }
        let _ = std::io::Write::write_all(&mut std::io::stderr(), &self.0);
    }
}

fn init_local_logging() {
    // Local stderr logging only; Gravbay sends zero telemetry or remote logs.
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(|| FilteredStderr(Vec::new()))
        .try_init();
}
