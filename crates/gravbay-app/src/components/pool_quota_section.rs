//! Combined Quota Tracker & per-member storage bars for the Storage Pool modal.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, relative, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::entry::format_bytes;
use gravbay_core::PoolQuotaSummary;

use crate::components::settings_modal::pill;
use crate::components::UiCallback;
use crate::icons::icon;
use crate::theme::Palette;

/// Render the Quota Tracker view inside the Storage Pool Manager modal.
pub(super) fn render_pool_quota_tab(
    p: Palette,
    quota: Option<&PoolQuotaSummary>,
    loading: bool,
    syncing: bool,
    last_sync_note: Option<&str>,
    on_refresh_quota: UiCallback,
    on_sync_now: UiCallback,
) -> impl IntoElement {
    let header_actions = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(
                    last_sync_note
                        .unwrap_or("Scan backends to import external files.")
                        .to_string(),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(pill(
                    p,
                    "pool-quota-refresh",
                    if loading { "Loading…" } else { "Refresh" },
                    false,
                    move |w, cx| {
                        if !loading {
                            on_refresh_quota(w, cx);
                        }
                    },
                ))
                .child(pill(
                    p,
                    "pool-sync-now",
                    if syncing { "Syncing…" } else { "Sync now" },
                    syncing,
                    move |w, cx| {
                        if !syncing {
                            on_sync_now(w, cx);
                        }
                    },
                )),
        );

    let mut body = div().flex().flex_col().gap(px(10.0)).child(header_actions);

    let Some(sum) = quota else {
        return body.child(
            div()
                .p(px(18.0))
                .rounded(px(10.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .text_center()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child(if loading {
                    "Checking storage quotas across pool members…"
                } else {
                    "Open this pool or click Refresh to view combined storage quota."
                }),
        );
    };

    let total_ratio = sum
        .total_limit_bytes
        .filter(|&l| l > 0)
        .map(|l| (sum.total_used_bytes as f32 / l as f32).clamp(0.0, 1.0));
    let total_label = match sum.total_limit_bytes {
        Some(lim) => format!(
            "{} used of {} ({} free)",
            format_bytes(sum.total_used_bytes),
            format_bytes(lim),
            format_bytes(lim.saturating_sub(sum.total_used_bytes)),
        ),
        None => format!("{} tracked (contains unlimited member)", format_bytes(sum.total_used_bytes)),
    };

    body = body.child(
        div()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .rounded(px(10.0))
            .bg(p.bg_input)
            .border_1()
            .border_color(p.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(icon(IconName::Cloud, 14.0, p.accent))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text_primary)
                                    .child("Combined storage pool"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.text_secondary)
                            .child(total_label),
                    ),
            )
            .child(progress_bar(p, total_ratio.unwrap_or(0.08), total_ratio.is_some())),
    );

    let mut rows = div()
        .id("pool-quota-rows")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .max_h(px(210.0))
        .overflow_y_scroll();

    for m in &sum.members {
        let ratio = m
            .limit_bytes
            .filter(|&l| l > 0)
            .map(|l| (m.used_bytes as f32 / l as f32).clamp(0.0, 1.0));
        let desc = match m.limit_bytes {
            Some(lim) => format!(
                "{} / {} · {} file(s){}",
                format_bytes(m.used_bytes),
                format_bytes(lim),
                m.file_count,
                if m.live_quota { " · Live" } else { " · Cap" }
            ),
            None => format!(
                "{} tracked · Unlimited · {} file(s)",
                format_bytes(m.used_bytes),
                m.file_count
            ),
        };
        rows = rows.child(
            div()
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .rounded(px(9.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .truncate()
                                .child(m.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.text_muted)
                                .child(desc),
                        ),
                )
                .child(progress_bar(p, ratio.unwrap_or(0.06), ratio.is_some())),
        );
    }

    body.child(rows)
}

fn progress_bar(p: Palette, ratio: f32, determinate: bool) -> impl IntoElement {
    let pct = (ratio.clamp(0.0, 1.0) * 100.0).max(if determinate && ratio > 0.0 { 2.0 } else { 0.0 });
    div()
        .w_full()
        .h(px(6.0))
        .rounded(px(999.0))
        .bg(p.bg_selected)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(pct / 100.0))
                .rounded(px(999.0))
                .bg(if ratio > 0.9 {
                    p.status_warning
                } else if determinate {
                    p.accent
                } else {
                    p.text_muted
                }),
        )
}
