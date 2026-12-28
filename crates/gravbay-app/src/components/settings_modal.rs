//! Material You Settings / Preferences modal (General, Transfers, Security & Known Hosts).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::config::{AppConfig, ConflictRule, RowDensity, ThemeMode};

use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::settings_security::render_security_tab;
use crate::components::transfer_filter::BANDWIDTH_PRESETS;
use crate::components::{ArgCallback, UiCallback};
use crate::state::modal::SettingsTab;
use crate::theme::Palette;

/// Callbacks emitted by the Settings dialog.
pub struct SettingsModalCallbacks {
    pub on_select_tab: ArgCallback<SettingsTab>,
    pub on_theme: ArgCallback<ThemeMode>,
    pub on_density: ArgCallback<RowDensity>,
    pub on_toggle_hidden: UiCallback,
    pub on_toggle_motion: UiCallback,
    pub on_toggle_auto_updates: UiCallback,
    pub on_check_updates: UiCallback,
    pub on_concurrency: ArgCallback<usize>,
    pub on_bandwidth_limit: ArgCallback<Option<u64>>,
    pub on_conflict_rule: ArgCallback<ConflictRule>,
    pub on_toggle_notify: UiCallback,
    pub on_toggle_verify_sha256: UiCallback,
    pub on_remove_host: ArgCallback<String>,
    pub on_export_bookmarks: UiCallback,
    pub on_export_encrypted_bookmarks: UiCallback,
    pub on_import_bookmarks: UiCallback,
    pub on_import_foreign_bookmarks: UiCallback,
    pub on_close: UiCallback,
}

/// Render the tabbed Settings dialog with zero telemetry controls and known hosts manager.
pub fn render_settings_modal(
    p: Palette,
    cfg: &AppConfig,
    tab: SettingsTab,
    known_hosts: &[(String, String)],
    pool_enc_card: gpui_kit::AnyElement,
    cb: SettingsModalCallbacks,
) -> impl IntoElement {
    let cb = Rc::new(cb);
    let tab_bar = render_tab_bar(p, tab, cb.clone());
    let content = match tab {
        SettingsTab::General => render_general_tab(p, cfg, cb.clone()).into_any_element(),
        SettingsTab::Transfers => render_transfers_tab(p, cfg, cb.clone()).into_any_element(),
        SettingsTab::Security => {
            render_security_tab(p, known_hosts, pool_enc_card, cb.clone()).into_any_element()
        }
    };

    let cb_close = cb.clone();
    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child("Saved locally · zero telemetry"),
        )
        .child(dialog_btn(
            p,
            "settings-close",
            "Done",
            true,
            false,
            Box::new(move |w, cx| (cb_close.on_close)(w, cx)),
        ));

    modal_shell(
        p,
        ModalHeader {
            title: "Settings",
            subtitle: Some(SharedString::from("Preferences, transfers & trusted hosts")),
            glyph: Some(IconName::Settings),
            icon_color: Some(p.text_primary),
            width: 520.0,
            reduce_motion: cfg.reduce_motion,
            anim_id: "settings",
        },
        None,
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(tab_bar)
            .child(content),
        footer,
    )
}

fn render_tab_bar(
    p: Palette,
    active: SettingsTab,
    cb: Rc<SettingsModalCallbacks>,
) -> impl IntoElement {
    let mut row = div()
        .p(px(3.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(999.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle);
    for (t, label, id) in [
        (SettingsTab::General, "General", "set-tab-general"),
        (SettingsTab::Transfers, "Transfers", "set-tab-transfers"),
        (SettingsTab::Security, "Security", "set-tab-security"),
    ] {
        let selected = active == t;
        let cb_t = cb.clone();
        row = row.child(
            div()
                .id(id)
                .flex_1()
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .bg(if selected { p.bg_selected } else { p.bg_input })
                .text_size(px(12.0))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .cursor_pointer()
                .on_click(move |_, w, cx| (cb_t.on_select_tab)(t, w, cx))
                .child(label),
        );
    }
    row
}

fn render_general_tab(
    p: Palette,
    cfg: &AppConfig,
    cb: Rc<SettingsModalCallbacks>,
) -> impl IntoElement {
    let cb_t1 = cb.clone();
    let cb_t2 = cb.clone();
    let cb_t3 = cb.clone();
    let cb_d1 = cb.clone();
    let cb_d2 = cb.clone();
    let cb_hid = cb.clone();
    let cb_mot = cb.clone();
    let cb_upd = cb.clone();
    let cb_chk = cb.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            setting_row(p, "Theme", "Follow OS or pin light/dark").child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(pill(
                        p,
                        "set-th-sys",
                        "System",
                        cfg.theme == ThemeMode::System,
                        move |w, cx| (cb_t1.on_theme)(ThemeMode::System, w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-th-lt",
                        "Light",
                        cfg.theme == ThemeMode::Light,
                        move |w, cx| (cb_t2.on_theme)(ThemeMode::Light, w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-th-dk",
                        "Dark",
                        cfg.theme == ThemeMode::Dark,
                        move |w, cx| (cb_t3.on_theme)(ThemeMode::Dark, w, cx),
                    )),
            ),
        )
        .child(
            setting_row(p, "Row density", "File list row height").child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(pill(
                        p,
                        "set-den-cmp",
                        "Compact",
                        cfg.row_density == RowDensity::Compact,
                        move |w, cx| (cb_d1.on_density)(RowDensity::Compact, w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-den-com",
                        "Comfortable",
                        cfg.row_density == RowDensity::Comfortable,
                        move |w, cx| (cb_d2.on_density)(RowDensity::Comfortable, w, cx),
                    )),
            ),
        )
        .child(toggle_row(
            p,
            "set-hidden",
            "Show hidden files",
            "Display dotfiles by default",
            cfg.show_hidden_files,
            move |w, cx| (cb_hid.on_toggle_hidden)(w, cx),
        ))
        .child(toggle_row(
            p,
            "set-motion",
            "Reduce motion",
            "Disable non-essential animations",
            cfg.reduce_motion,
            move |w, cx| (cb_mot.on_toggle_motion)(w, cx),
        ))
        .child(
            setting_row(p, "Updates", "Check GitHub Releases on startup").child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(pill(
                        p,
                        "set-auto-upd",
                        if cfg.auto_check_updates {
                            "Auto: On"
                        } else {
                            "Auto: Off"
                        },
                        cfg.auto_check_updates,
                        move |w, cx| (cb_upd.on_toggle_auto_updates)(w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-check-now",
                        "Check now",
                        false,
                        move |w, cx| (cb_chk.on_check_updates)(w, cx),
                    )),
            ),
        )
}

fn render_transfers_tab(
    p: Palette,
    cfg: &AppConfig,
    cb: Rc<SettingsModalCallbacks>,
) -> impl IntoElement {
    let cur = cfg.max_concurrent_transfers.clamp(1, 16);
    let cb_dec = cb.clone();
    let cb_inc = cb.clone();
    let rules = [
        (ConflictRule::Ask, "Ask", "set-cf-ask"),
        (ConflictRule::Overwrite, "Overwrite", "set-cf-ovr"),
        (ConflictRule::Skip, "Skip", "set-cf-skp"),
        (ConflictRule::Rename, "Rename", "set-cf-ren"),
    ];
    let mut rule_pills = div().flex().flex_wrap().gap(px(4.0));
    for (r, label, id) in rules {
        let cb_r = cb.clone();
        rule_pills = rule_pills.child(pill(
            p,
            id,
            label,
            cfg.default_conflict_rule == r,
            move |w, cx| {
                (cb_r.on_conflict_rule)(r, w, cx);
            },
        ));
    }

    let mut bw_pills = div().flex().flex_wrap().gap(px(4.0));
    let active_bw = cfg.max_bandwidth_kbps.filter(|v| *v > 0);
    for &(kbps, label) in BANDWIDTH_PRESETS {
        let cb_b = cb.clone();
        let id: &'static str = match kbps {
            None => "set-bw-0",
            Some(1024) => "set-bw-1024",
            Some(5120) => "set-bw-5120",
            Some(10240) => "set-bw-10240",
            Some(25600) => "set-bw-25600",
            Some(_) => "set-bw-custom",
        };
        bw_pills = bw_pills.child(pill(
            p,
            id,
            label,
            active_bw == kbps,
            move |w, cx| {
                (cb_b.on_bandwidth_limit)(kbps, w, cx);
            },
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            setting_row(p, "Max concurrent", "Simultaneous active transfers (1–16)").child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(pill(p, "set-conc-dec", "−", false, move |w, cx| {
                        (cb_dec.on_concurrency)(cur.saturating_sub(1).max(1), w, cx)
                    }))
                    .child(
                        div()
                            .w(px(28.0))
                            .text_center()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_primary)
                            .child(cur.to_string()),
                    )
                    .child(pill(p, "set-conc-inc", "+", false, move |w, cx| {
                        (cb_inc.on_concurrency)((cur + 1).min(16), w, cx)
                    })),
            ),
        )
        .child(
            setting_row(
                p,
                "Speed limit",
                "Global bandwidth cap across active transfers",
            )
            .child(bw_pills),
        )
        .child(
            setting_row(
                p,
                "File conflicts",
                "Default policy when destination exists",
            )
            .child(rule_pills),
        )
        .child({
            let cb_n = cb.clone();
            toggle_row(
                p,
                "set-notify-done",
                "Desktop notifications",
                "Notify when background transfers finish",
                cfg.notify_on_complete,
                move |w, cx| (cb_n.on_toggle_notify)(w, cx),
            )
        })
        .child({
            let cb_v = cb.clone();
            toggle_row(
                p,
                "set-verify-sha",
                "Verify SHA-256",
                "Auto-check checksum after transfer (≤ 500 MiB)",
                cfg.verify_sha256,
                move |w, cx| (cb_v.on_toggle_verify_sha256)(w, cx),
            )
        })
}

pub(crate) fn setting_row(p: Palette, title: &'static str, desc: &'static str) -> gpui_kit::Div {
    div()
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child(desc),
                ),
        )
}

fn toggle_row(
    p: Palette,
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    setting_row(p, title, desc).child(pill(p, id, if on { "On" } else { "Off" }, on, on_click))
}

pub(crate) fn pill(
    p: Palette,
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .h(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(if active {
            p.bg_selected
        } else {
            p.bg_pill_idle
        })
        .border_1()
        .border_color(if active { p.accent } else { p.border_subtle })
        .text_size(px(11.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .hover(move |s| s.bg(if active { p.bg_selected } else { p.bg_hover }))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}
