//! Security tab for Settings modal (trusted known hosts & secret-free bookmark backup).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};

use crate::components::settings_modal::{pill, setting_row, SettingsModalCallbacks};
use crate::icons::icon;
use crate::theme::Palette;

/// Render the Security tab listing stored SSH/TLS host fingerprints and JSON backup controls.
pub(crate) fn render_security_tab(
    p: Palette,
    known_hosts: &[(String, String)],
    pool_enc_card: gpui_kit::AnyElement,
    cb: Rc<SettingsModalCallbacks>,
) -> impl IntoElement {
    let cb_exp = cb.clone();
    let cb_exp_enc = cb.clone();
    let cb_imp = cb.clone();
    let cb_imp_ext = cb.clone();

    let mut host_list = div()
        .id("kh-list")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .max_h(px(190.0))
        .overflow_y_scroll();

    if known_hosts.is_empty() {
        host_list = host_list.child(
            div()
                .py(px(16.0))
                .text_center()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child("No trusted SSH/TLS host keys stored yet."),
        );
    } else {
        for (idx, (endpoint, fp)) in known_hosts.iter().enumerate() {
            let ep = endpoint.clone();
            let cb_rm = cb.clone();
            host_list = host_list.child(host_row(p, idx, endpoint, fp, move |w, cx| {
                (cb_rm.on_remove_host)(ep.clone(), w, cx);
            }));
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(pool_enc_card)
        .child(
            div()
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .rounded(px(10.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child("Trusted known hosts"),
                )
                .child(host_list),
        )
        .child(
            setting_row(p, "Bookmarks backup", "JSON or GBE1-encrypted (zero passwords)").child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(pill(
                        p,
                        "set-bm-export",
                        "Export JSON",
                        false,
                        move |w, cx| (cb_exp.on_export_bookmarks)(w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-bm-export-enc",
                        "Export .gbe",
                        false,
                        move |w, cx| (cb_exp_enc.on_export_encrypted_bookmarks)(w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-bm-import",
                        "Import Backup",
                        false,
                        move |w, cx| (cb_imp.on_import_bookmarks)(w, cx),
                    ))
                    .child(pill(
                        p,
                        "set-bm-import-ext",
                        "Import Client…",
                        false,
                        move |w, cx| (cb_imp_ext.on_import_foreign_bookmarks)(w, cx),
                    )),
            ),
        )
}

fn host_row(
    p: Palette,
    idx: usize,
    endpoint: &str,
    fingerprint: &str,
    on_remove: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .px(px(10.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(8.0))
        .bg(p.bg_window)
        .border_1()
        .border_color(p.border_subtle)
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(endpoint.to_string()),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.text_muted)
                        .truncate()
                        .child(fingerprint.to_string()),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("kh-rm-{idx}")))
                .w(px(26.0))
                .h(px(26.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.0))
                .hover(move |s| s.bg(p.bg_hover))
                .cursor_pointer()
                .on_click(move |_, w, cx| on_remove(w, cx))
                .child(icon(IconName::Trash, 13.0, p.status_error)),
        )
}
