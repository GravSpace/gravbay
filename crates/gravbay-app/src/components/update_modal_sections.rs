//! Download progress, ready verification, and error banners for the auto-update dialog.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::{div, px, relative, FontWeight, IntoElement, ParentElement, Styled};
use gravbay_core::entry::format_bytes;
use gravbay_transfer::format_eta;

use crate::components::update_modal_hero::{success_tint, warning_tint};
use crate::icons::icon;
use crate::motion::{animate_pulse, animate_spin_icon};
use crate::theme::Palette;
use crate::updater::UpdateDraft;

/// Render the M3 linear download progress card with percentage, speed, and ETA.
pub(crate) fn render_download_progress(
    p: Palette,
    draft: &UpdateDraft,
    speed_bps: u64,
    reduce_motion: bool,
) -> impl IntoElement {
    let known_total = draft.total_bytes > 0;
    let pct = draft.progress();
    let pct_label = if known_total {
        format!("{}%", (pct * 100.0).round() as u32)
    } else {
        "—".to_string()
    };
    let speed_eta = format_speed_eta(draft, speed_bps, known_total);
    let fill = div()
        .h_full()
        .w(relative(if known_total { pct } else { 0.36 }))
        .rounded(px(999.0))
        .bg(p.primary);

    div()
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(14.0))
        .bg(p.secondary_container)
        .border_1()
        .border_color(p.border_pill_active)
        .child(progress_header(p, pct_label, speed_eta, reduce_motion))
        .child(
            div()
                .w_full()
                .h(px(8.0))
                .rounded(px(999.0))
                .bg(p.bg_surface)
                .overflow_hidden()
                .child(if known_total {
                    fill.into_any_element()
                } else {
                    animate_pulse(fill, "upd-bar-pulse", reduce_motion)
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.0))
                .text_color(p.text_secondary)
                .child(format!(
                    "{} / {}",
                    format_bytes(draft.downloaded_bytes),
                    if known_total {
                        format_bytes(draft.total_bytes)
                    } else {
                        "Unknown size".to_string()
                    }
                ))
                .child("Verifies SHA-256 on completion"),
        )
}

fn progress_header(
    p: Palette,
    pct_label: String,
    speed_eta: String,
    reduce_motion: bool,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(animate_spin_icon(
                    IconName::LoaderCircle,
                    13.0,
                    p.primary,
                    "upd-dl-spin",
                    reduce_motion,
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_secondary_container)
                        .child("Downloading update…"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.primary)
                        .child(pct_label),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.on_secondary_container)
                .child(speed_eta),
        )
}

fn format_speed_eta(draft: &UpdateDraft, speed_bps: u64, known_total: bool) -> String {
    if speed_bps == 0 {
        return "Starting…".to_string();
    }
    let eta = if known_total {
        draft
            .total_bytes
            .checked_sub(draft.downloaded_bytes)
            .and_then(|rem| rem.checked_div(speed_bps))
            .map(|s| format!(" · ETA {}", format_eta(s)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    format!("{}/s{eta}", format_bytes(speed_bps))
}

/// Render the ready banner distinguishing SHA-256 verified vs unverified downloads.
pub(crate) fn render_ready_banner(p: Palette, path: &Path, verified: bool) -> impl IntoElement {
    let (bg, fg, glyph, title) = if verified {
        (
            success_tint(p),
            p.status_success,
            IconName::CircleCheck,
            "Ready to install · SHA-256 verified",
        )
    } else {
        (
            warning_tint(p),
            p.status_warning,
            IconName::ShieldAlert,
            "Downloaded · no checksum published",
        )
    };
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("installer");
    let parent = path
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();

    div()
        .p(px(12.0))
        .flex()
        .items_start()
        .gap(px(10.0))
        .rounded(px(14.0))
        .bg(bg)
        .border_1()
        .border_color(p.border_subtle)
        .child(div().mt(px(1.0)).child(icon(glyph, 16.0, fg)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(file_name.to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_secondary)
                        .truncate()
                        .child(parent),
                ),
        )
}

/// Render the M3 error container when update download or checksum verification fails.
pub(crate) fn render_error_banner(p: Palette, error: &str) -> impl IntoElement {
    div()
        .p(px(12.0))
        .flex()
        .items_start()
        .gap(px(10.0))
        .rounded(px(14.0))
        .bg(p.error_container)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .mt(px(1.0))
                .child(icon(IconName::ShieldAlert, 16.0, p.status_error)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.on_error_container)
                        .child("Download failed"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.on_error_container)
                        .child(error.to_string()),
                ),
        )
}
