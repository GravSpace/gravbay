//! Safety, `ProxyJump`, and single-backend `GBE1` encryption controls for Bookmark form (`N10`–`N12`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::ProtocolKind;

use crate::components::modal_ui::{checkbox_card, label_text, password_field_row};
use crate::components::{ArgCallback, UiCallback};
use crate::icons::icon;
use crate::state::BookmarkDraft;
use crate::theme::Palette;

/// Callbacks for the advanced safety/encryption/jump section inside `bookmark_modal`.
pub struct BookmarkAdvancedCallbacks {
    pub on_toggle_open: UiCallback,
    pub on_env_tag: ArgCallback<Option<String>>,
    pub on_toggle_read_only: UiCallback,
    pub on_jump_bookmark: ArgCallback<Option<String>>,
    pub on_toggle_encrypt: UiCallback,
}

/// Returns `true` when the draft enables any option inside the collapsible Advanced section.
pub fn has_active_advanced(draft: &BookmarkDraft) -> bool {
    draft.env_tag.is_some()
        || draft.read_only
        || (draft.protocol == ProtocolKind::Sftp && draft.jump_bookmark_id.is_some())
        || (draft.encrypt_files
            && !matches!(draft.protocol, ProtocolKind::Telegram | ProtocolKind::Local))
}

fn active_summary(draft: &BookmarkDraft, ssh_jump_options: &[(String, String)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(tag) = &draft.env_tag {
        let mut chars = tag.chars();
        if let Some(first) = chars.next() {
            parts.push(format!("{}{}", first.to_uppercase(), chars.as_str()));
        }
    }
    if draft.read_only {
        parts.push("Read-only".to_string());
    }
    if draft.protocol == ProtocolKind::Sftp {
        if let Some(jid) = &draft.jump_bookmark_id {
            let label = ssh_jump_options
                .iter()
                .find(|(id, _)| id == jid)
                .map(|(_, name)| format!("Jump: {name}"))
                .unwrap_or_else(|| "ProxyJump".to_string());
            parts.push(label);
        }
    }
    if draft.encrypt_files && !matches!(draft.protocol, ProtocolKind::Telegram | ProtocolKind::Local)
    {
        parts.push("Encrypted".to_string());
    }
    if parts.is_empty() {
        "Optional".to_string()
    } else {
        parts.join(" · ")
    }
}

/// Render collapsible environment tag, Read-Only guard, SFTP `ProxyJump`, and `GBE1` encryption.
pub fn render_bookmark_advanced(
    p: Palette,
    draft: &BookmarkDraft,
    open: bool,
    enc_input: &Entity<InputState>,
    ssh_jump_options: &[(String, String)],
    cb: BookmarkAdvancedCallbacks,
) -> impl IntoElement {
    let summary = active_summary(draft, ssh_jump_options);
    let has_active = has_active_advanced(draft);
    let header = div()
        .id("bm-advanced-toggle")
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .px(px(2.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.opacity(0.88))
        .on_click(move |_, w, cx| (cb.on_toggle_open)(w, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon(
                    if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                    13.0,
                    p.text_secondary,
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_primary)
                        .child("Advanced & safety"),
                ),
        )
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(if has_active && !open {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if has_active && !open {
                    p.primary
                } else {
                    p.text_muted
                })
                .truncate()
                .child(summary),
        );

    let mut box_el = div()
        .mt(px(2.0))
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(p.bg_input)
        .border_1()
        .border_color(p.border_subtle)
        .child(header);

    if !open {
        return box_el;
    }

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

    box_el = box_el
        .child(div().h(px(1.0)).w_full().bg(p.border_subtle))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_active_advanced_ignores_telegram_and_local_encrypt_flag() {
        let mut d = BookmarkDraft::empty();
        assert!(!has_active_advanced(&d));

        d.protocol = ProtocolKind::Telegram;
        d.encrypt_files = true;
        assert!(!has_active_advanced(&d));

        d.protocol = ProtocolKind::Sftp;
        assert!(has_active_advanced(&d));
    }

    #[test]
    fn active_summary_formats_selected_options() {
        let mut d = BookmarkDraft::empty();
        d.env_tag = Some("prod".to_string());
        d.read_only = true;
        d.jump_bookmark_id = Some("j1".to_string());
        let opts = vec![("j1".to_string(), "Bastion".to_string())];
        assert_eq!(active_summary(&d, &opts), "Prod · Read-only · Jump: Bastion");
    }
}
