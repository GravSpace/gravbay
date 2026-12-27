//! Material You Storage Pool Manager modal (Members & Routing, Quota Tracker, Group Encryption).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::{PoolEncryptionSettings, RoutingPolicy};

use crate::components::modal_ui::{dialog_btn, modal_shell, ModalHeader};
use crate::components::pool_quota_section::render_pool_quota_tab;
use crate::components::settings_modal::{pill, setting_row};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::state::pool::{PoolDraft, PoolModalTab};
use crate::theme::Palette;

/// Callbacks emitted by the Storage Pool Manager modal.
pub struct PoolModalCallbacks {
    pub on_select_tab: ArgCallback<PoolModalTab>,
    pub on_routing: ArgCallback<RoutingPolicy>,
    pub on_toggle_member: ArgCallback<String>,
    pub on_move_priority: ArgCallback<(String, i32)>,
    pub on_refresh_quota: UiCallback,
    pub on_sync_now: UiCallback,
    pub on_open_group_encryption: UiCallback,
    pub on_delete: Option<UiCallback>,
    pub on_save: UiCallback,
    pub on_cancel: UiCallback,
}

/// Render the 560 px Material You Storage Pool Manager dialog.
#[allow(clippy::too_many_arguments)]
pub fn render_pool_modal(
    p: Palette,
    draft: &PoolDraft,
    name_input: &Entity<InputState>,
    group_enc: &PoolEncryptionSettings,
    has_group_key: bool,
    reduce_motion: bool,
    cb: PoolModalCallbacks,
) -> impl IntoElement {
    let cb = Rc::new(cb);
    let title = if draft.id.is_some() {
        "Manage Storage Pool"
    } else {
        "New Storage Pool"
    };

    let tabs = render_tabs(p, draft.tab, cb.clone());
    let body = match draft.tab {
        PoolModalTab::Members => render_members_tab(p, draft, name_input, cb.clone()).into_any_element(),
        PoolModalTab::Quota => {
            let cb_r = cb.clone();
            let cb_s = cb.clone();
            render_pool_quota_tab(
                p,
                draft.quota.as_ref(),
                draft.loading_quota,
                draft.syncing,
                draft.last_sync_note.as_deref(),
                Box::new(move |w, cx| (cb_r.on_refresh_quota)(w, cx)),
                Box::new(move |w, cx| (cb_s.on_sync_now)(w, cx)),
            )
            .into_any_element()
        }
        PoolModalTab::Encryption => {
            render_encryption_summary_tab(p, draft, group_enc, has_group_key, cb.clone())
                .into_any_element()
        }
    };

    let cb_cancel = cb.clone();
    let cb_save = cb.clone();
    let mut left_footer = div().flex().items_center().gap(px(8.0));
    if let Some(on_del) = cb.on_delete.as_ref() {
        let _ = on_del;
        let cb_del = cb.clone();
        left_footer = left_footer.child(dialog_btn(
            p,
            "pool-delete",
            "Delete",
            false,
            true,
            Box::new(move |w, cx| {
                if let Some(f) = cb_del.on_delete.as_ref() {
                    f(w, cx);
                }
            }),
        ));
    }

    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .child(left_footer)
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(dialog_btn(
                    p,
                    "pool-cancel",
                    "Cancel",
                    false,
                    false,
                    Box::new(move |w, cx| (cb_cancel.on_cancel)(w, cx)),
                ))
                .child(dialog_btn(
                    p,
                    "pool-save",
                    if draft.id.is_some() { "Save pool" } else { "Create pool" },
                    true,
                    false,
                    Box::new(move |w, cx| (cb_save.on_save)(w, cx)),
                )),
        );

    modal_shell(
        p,
        ModalHeader {
            title,
            subtitle: Some(SharedString::from("Unified multi-backend drive & smart routing")),
            glyph: Some(IconName::Database),
            icon_color: Some(p.accent),
            width: 560.0,
            reduce_motion,
            anim_id: "pool-mgr",
        },
        None,
        div().flex().flex_col().gap(px(12.0)).child(tabs).child(body),
        footer,
    )
}

fn render_tabs(p: Palette, active: PoolModalTab, cb: Rc<PoolModalCallbacks>) -> impl IntoElement {
    let mut bar = div()
        .p(px(3.0))
        .flex()
        .gap(px(4.0))
        .rounded(px(999.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle);
    for (tab, label, id) in [
        (PoolModalTab::Members, "Members & Routing", "pool-tab-members"),
        (PoolModalTab::Quota, "Quota Tracker", "pool-tab-quota"),
        (PoolModalTab::Encryption, "Group Encryption", "pool-tab-enc"),
    ] {
        let selected = active == tab;
        let cb_t = cb.clone();
        bar = bar.child(
            div()
                .id(id)
                .flex_1()
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(999.0))
                .bg(if selected { p.bg_selected } else { p.bg_input })
                .text_size(px(11.5))
                .font_weight(if selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .text_color(if selected { p.text_primary } else { p.text_secondary })
                .cursor_pointer()
                .on_click(move |_, w, cx| (cb_t.on_select_tab)(tab, w, cx))
                .child(label),
        );
    }
    bar
}

fn render_members_tab(
    p: Palette,
    draft: &PoolDraft,
    name_input: &Entity<InputState>,
    cb: Rc<PoolModalCallbacks>,
) -> impl IntoElement {
    let cb_ma = cb.clone();
    let cb_rr = cb.clone();
    let cb_pr = cb.clone();

    let mut member_rows = div()
        .id("pool-members-list")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .max_h(px(200.0))
        .overflow_y_scroll();

    if draft.members.is_empty() {
        member_rows = member_rows.child(
            div()
                .py(px(16.0))
                .text_center()
                .text_size(px(12.0))
                .text_color(p.text_muted)
                .child("Add bookmarks (S3, WebDAV, SFTP, Google Drive, Telegram) first."),
        );
    } else {
        for m in &draft.members {
            let id_toggle = m.bookmark_id.clone();
            let id_up = m.bookmark_id.clone();
            let id_dn = m.bookmark_id.clone();
            let cb_t = cb.clone();
            let cb_u = cb.clone();
            let cb_d = cb.clone();
            let sub = if m.self_encrypted {
                format!("{} · Self-encrypted", m.protocol)
            } else {
                format!("{} · {}", m.protocol, m.root_prefix)
            };
            member_rows = member_rows.child(
                div()
                    .px(px(10.0))
                    .py(px(7.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .rounded(px(9.0))
                    .bg(p.bg_input)
                    .border_1()
                    .border_color(if m.included { p.accent } else { p.border_subtle })
                    .child(
                        div()
                            .id(SharedString::from(format!("pm-tog-{}", m.bookmark_id)))
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| (cb_t.on_toggle_member)(id_toggle.clone(), w, cx))
                            .child(icon(
                                if m.included { IconName::Check } else { IconName::Plus },
                                13.0,
                                if m.included { p.accent } else { p.text_muted },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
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
                                            .truncate()
                                            .child(sub),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(dyn_pill(
                                p,
                                SharedString::from(format!("pm-up-{}", m.bookmark_id)),
                                "↑",
                                move |w, cx| (cb_u.on_move_priority)((id_up.clone(), -1), w, cx),
                            ))
                            .child(dyn_pill(
                                p,
                                SharedString::from(format!("pm-dn-{}", m.bookmark_id)),
                                "↓",
                                move |w, cx| (cb_d.on_move_priority)((id_dn.clone(), 1), w, cx),
                            )),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_secondary)
                        .child("Pool name"),
                )
                .child(Input::new(name_input).cleanable(false)),
        )
        .child(
            setting_row(p, "Upload routing", "Pick how new files select a member").child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(pill(
                        p,
                        "pool-rt-avail",
                        "Most free",
                        draft.routing == RoutingPolicy::MostAvailable,
                        move |w, cx| (cb_ma.on_routing)(RoutingPolicy::MostAvailable, w, cx),
                    ))
                    .child(pill(
                        p,
                        "pool-rt-rr",
                        "Round robin",
                        draft.routing == RoutingPolicy::RoundRobin,
                        move |w, cx| (cb_rr.on_routing)(RoutingPolicy::RoundRobin, w, cx),
                    ))
                    .child(pill(
                        p,
                        "pool-rt-pri",
                        "Priority",
                        draft.routing == RoutingPolicy::PriorityOrder,
                        move |w, cx| (cb_pr.on_routing)(RoutingPolicy::PriorityOrder, w, cx),
                    )),
            ),
        )
        .child(member_rows)
}

fn dyn_pill(
    p: Palette,
    id: SharedString,
    label: &'static str,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(p.bg_window)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.bg(p.bg_hover))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label)
}

fn render_encryption_summary_tab(
    p: Palette,
    draft: &PoolDraft,
    group_enc: &PoolEncryptionSettings,
    has_group_key: bool,
    cb: Rc<PoolModalCallbacks>,
) -> impl IntoElement {
    let cb_open = cb.clone();
    let self_enc_count = draft
        .members
        .iter()
        .filter(|m| m.included && m.self_encrypted)
        .count();

    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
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
                                .child(icon(IconName::Lock, 14.0, p.text_primary))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .child("Shared Pool Group Encryption"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if !group_enc.mode.is_enabled() {
                                    p.text_muted
                                } else if has_group_key {
                                    p.status_success
                                } else {
                                    p.status_warning
                                })
                                .child(if !group_enc.mode.is_enabled() {
                                    "Off"
                                } else if has_group_key {
                                    group_enc.mode.label()
                                } else {
                                    "Passphrase missing"
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .child("One passphrase in your OS keychain protects the entire Storage Pools group."),
                )
                .child(
                    div()
                        .pt(px(4.0))
                        .child(dialog_btn(
                            p,
                            "pool-open-group-enc",
                            "Open Settings → Security",
                            false,
                            false,
                            Box::new(move |w, cx| (cb_open.on_open_group_encryption)(w, cx)),
                        )),
                ),
        )
        .child(
            div()
                .p(px(10.0))
                .rounded(px(9.0))
                .bg(p.bg_input)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.0))
                .text_color(p.text_secondary)
                .child(if self_enc_count > 0 && group_enc.skip_if_member_encrypted {
                    format!(
                        "{self_enc_count} included member(s) already encrypt payloads (e.g. Telegram Drive) — double-encryption is automatically skipped."
                    )
                } else {
                    "New files uploaded through this pool follow the group encryption mode above.".to_string()
                }),
        )
}
