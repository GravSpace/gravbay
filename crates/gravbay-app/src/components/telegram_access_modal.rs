//! Material You Manage Access dialog for Telegram Drive channels and supergroups.

use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::MemberRole;

use crate::components::modal_ui::{dialog_btn, modal_shell_svg_tinted, ModalHeader};
use crate::components::telegram_access_hero::{render_access_hero, render_index_card};
use crate::components::telegram_access_invites::{
    render_default_upload_card, render_invite_user_row, render_invites_section,
};
use crate::components::telegram_access_key::render_encryption_key_card;
use crate::components::telegram_access_sections::render_members_section;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::SHIELD_USER_ICON_PATH;
use crate::state::telegram::TelegramAccessDraft;
use crate::theme::Palette;

/// Callbacks wired from `GravbayApp` into the Manage Access modal.
pub struct TelegramAccessCallbacks {
    pub on_close: UiCallback,
    pub on_refresh: UiCallback,
    pub on_copy_id: ArgCallback<String>,
    pub on_create_invite: UiCallback,
    pub on_copy_invite: ArgCallback<String>,
    pub on_revoke_invite: ArgCallback<String>,
    pub on_invite_username: UiCallback,
    pub on_set_role: ArgCallback<(i64, Option<i64>, MemberRole)>,
    pub on_toggle_default_upload: ArgCallback<bool>,
    pub on_compact_index: UiCallback,
    pub on_rebuild_index: UiCallback,
    pub on_toggle_reveal_key: UiCallback,
    pub on_copy_key: UiCallback,
    pub on_copy_bundle: UiCallback,
}

/// Render the Material You Telegram Drive Manage Access modal (`560 px`).
pub fn render_telegram_access_modal(
    p: Palette,
    draft: &TelegramAccessDraft,
    username_input: &Entity<InputState>,
    reduce_motion: bool,
    cb: TelegramAccessCallbacks,
) -> impl IntoElement {
    let subtitle = draft
        .snapshot
        .as_ref()
        .map(|s| SharedString::from(format!("{} · {}", draft.bookmark_name, s.summary.target_kind)))
        .unwrap_or_else(|| SharedString::from(draft.bookmark_name.clone()));

    let mut body = div()
        .id("tg-access-body-scroll")
        .max_h(px(540.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(14.0));

    if let Some(err) = &draft.error {
        body = body.child(
            div()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(12.0))
                .bg(p.error_container)
                .border_1()
                .border_color(p.status_error)
                .text_size(px(12.0))
                .text_color(p.on_error_container)
                .child(err.clone()),
        );
    }

    if draft.loading && draft.snapshot.is_none() {
        body = body.child(
            div()
                .py(px(36.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child("Loading members and invite links…"),
        );
    } else if let Some(snap) = &draft.snapshot {
        body = body.child(render_access_hero(
            p,
            snap,
            draft.encrypt_files,
            cb.on_copy_id,
        ));
        body = body.child(render_index_card(
            p,
            snap.summary.oplog_pending,
            snap.summary.role_label == "Admin",
            draft.busy,
            cb.on_compact_index,
            cb.on_rebuild_index,
        ));
        if draft.encrypt_files && !snap.summary.is_saved_messages {
            body = body.child(render_encryption_key_card(
                p,
                draft,
                cb.on_toggle_reveal_key,
                cb.on_copy_key,
                cb.on_copy_bundle,
            ));
        }
        if snap.summary.is_saved_messages {
            body = body.child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .bg(p.bg_pane)
                    .border_1()
                    .border_color(p.border_subtle)
                    .text_size(px(12.0))
                    .text_color(p.text_muted)
                    .child("Saved Messages is private to your account and does not support members or invite links."),
            );
        } else {
            if snap.can_toggle_default_upload {
                body = body.child(render_default_upload_card(
                    p,
                    snap.default_read_only,
                    draft.busy,
                    cb.on_toggle_default_upload,
                ));
            }
            if snap.summary.can_manage_members {
                body = body.child(render_invites_section(
                    p,
                    &snap.invites,
                    draft.busy,
                    cb.on_create_invite,
                    cb.on_copy_invite,
                    cb.on_revoke_invite,
                ));
                body = body.child(render_invite_user_row(
                    p,
                    username_input,
                    draft.busy,
                    cb.on_invite_username,
                ));
            }
            body = body.child(render_members_section(
                p,
                &snap.members,
                snap.summary.can_manage_members,
                draft.busy,
                cb.on_set_role,
            ));
        }
    }

    let close_rc = std::rc::Rc::new(cb.on_close);
    let c1 = close_rc.clone();
    let c2 = close_rc;

    let footer = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .child(dialog_btn(
            p,
            "tg-acc-refresh",
            "Refresh",
            false,
            false,
            cb.on_refresh,
        ))
        .child(dialog_btn(
            p,
            "tg-acc-done",
            "Done",
            true,
            false,
            Box::new(move |w, cx| c2(w, cx)),
        ));

    modal_shell_svg_tinted(
        p,
        ModalHeader {
            title: "Manage access",
            subtitle: Some(subtitle),
            glyph: None,
            icon_color: Some(p.primary),
            width: 560.0,
            reduce_motion,
            anim_id: "tg-access-modal",
        },
        SHIELD_USER_ICON_PATH,
        p.primary_container,
        Some(Box::new(move |w, cx| c1(w, cx))),
        body,
        footer,
    )
}
