//! Safety, `ProxyJump`, and single-backend `GBE1` encryption controls for Bookmark form (`N10`–`N12`).

use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::ProtocolKind;

use crate::components::modal_ui::{checkbox_card, label_text, password_field_row};
use crate::components::{ArgCallback, UiCallback};
use crate::state::BookmarkDraft;
use crate::theme::Palette;

/// Callbacks for the advanced safety/encryption/jump section inside `bookmark_modal`.
pub struct BookmarkAdvancedCallbacks {
    pub on_env_tag: ArgCallback<Option<String>>,
    pub on_toggle_read_only: UiCallback,
    pub on_jump_bookmark: ArgCallback<Option<String>>,
    pub on_toggle_encrypt: UiCallback,
}

/// Render environment tag, Read-Only guard, SFTP `ProxyJump`, and optional `GBE1` encryption controls.
pub fn render_bookmark_advanced(
    p: Palette,
    draft: &BookmarkDraft,
    enc_input: &Entity<InputState>,
    ssh_jump_options: &[(String, String)],
    cb: BookmarkAdvancedCallbacks,
) -> impl IntoElement {
    let cb_env = Rc::new(cb.on_env_tag);
    let mut env_row = div().flex().flex_wrap().items_center().gap(px(6.0));
    for (val, label, id) in [
        (None, "None", "bm-env-none"),
        (Some("dev"), "Dev", "bm-env-dev"),
        (Some("staging"), "Staging", "bm-env-staging"),
        (Some("prod"), "Prod", "bm-env-prod"),
    ] {
        let active = draft.env_tag.as_deref() == val;
        let cb_c = cb_env.clone();
        let next = val.map(str::to_string);
        env_row = env_row.child(chip(p, id, label, active, move |w, cx| {
            cb_c(next.clone(), w, cx);
        }));
    }

    let mut box_el = div()
        .mt(px(4.0))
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
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label_text(p, "Environment tag"))
                .child(env_row),
        )
        .child(checkbox_card(
            p,
            "bm-read-only",
            "Read-only guard (block write/delete/rename)",
            draft.read_only,
            cb.on_toggle_read_only,
        ));

    if draft.protocol == ProtocolKind::Sftp && !ssh_jump_options.is_empty() {
        let cb_j = Rc::new(cb.on_jump_bookmark);
        let mut jump_row = div().flex().flex_wrap().items_center().gap(px(6.0));
        let cb_none = cb_j.clone();
        jump_row = jump_row.child(chip(
            p,
            "bm-jump-none",
            "Direct",
            draft.jump_bookmark_id.is_none(),
            move |w, cx| cb_none(None, w, cx),
        ));
        for (idx, (id, name)) in ssh_jump_options.iter().enumerate() {
            let active = draft.jump_bookmark_id.as_deref() == Some(id.as_str());
            let jid = id.clone();
            let cb_c = cb_j.clone();
            jump_row = jump_row.child(chip(
                p,
                SharedString::from(format!("bm-jump-{idx}")),
                name.clone(),
                active,
                move |w, cx| cb_c(Some(jid.clone()), w, cx),
            ));
        }
        box_el = box_el.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label_text(p, "SSH ProxyJump bastion"))
                .child(jump_row),
        );
    }

    if !matches!(draft.protocol, ProtocolKind::Telegram | ProtocolKind::Local) {
        box_el = box_el.child(checkbox_card(
            p,
            "bm-enc-generic",
            "Encrypt uploaded files (GBE1 · AES-256-GCM)",
            draft.encrypt_files,
            cb.on_toggle_encrypt,
        ));
        if draft.encrypt_files {
            box_el = box_el.child(password_field_row(
                p,
                "Encryption passphrase (OS keychain)",
                enc_input,
            ));
        }
    }

    box_el
}

fn chip(
    p: Palette,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px(px(9.0))
        .py(px(3.5))
        .rounded(px(999.0))
        .bg(if active {
            p.primary_container
        } else {
            p.bg_pill_idle
        })
        .border_1()
        .border_color(if active {
            p.primary_container
        } else {
            p.border_subtle
        })
        .text_size(px(11.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            p.on_primary_container
        } else {
            p.text_secondary
        })
        .cursor_pointer()
        .hover(move |s| s.opacity(0.9))
        .on_click(move |_, w, cx| on_click(w, cx))
        .child(label.into())
}
