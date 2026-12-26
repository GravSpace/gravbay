//! Invite links, default upload permission, and `@username` invite controls.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::RemoteInviteLink;

use crate::components::telegram_access_sections::small_icon_btn;
use crate::components::{ArgCallback, UiCallback};
use crate::icons::{icon, svg_icon, USER_PLUS_ICON_PATH};
use crate::theme::Palette;

/// Render the default upload permission toggle card for Supergroups.
pub(super) fn render_default_upload_card(
    p: Palette,
    default_read_only: bool,
    busy: bool,
    on_toggle: ArgCallback<bool>,
) -> impl IntoElement {
    let allow_now = !default_read_only;
    let label = if allow_now {
        "Uploading allowed"
    } else {
        "Read-only default"
    };
    let next = !allow_now;
    let mut btn = div()
        .id("tg-acc-default-upload")
        .h(px(28.0))
        .px(px(12.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(if allow_now {
            p.secondary_container
        } else {
            p.bg_surface
        })
        .border_1()
        .border_color(if allow_now {
            p.border_pill_active
        } else {
            p.border_subtle
        })
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if busy {
            p.text_muted
        } else if allow_now {
            p.on_secondary_container
        } else {
            p.text_primary
        })
        .child(label);
    if !busy {
        btn = btn
            .hover(move |s| s.opacity(0.9))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_toggle(next, w, cx));
    }
    div()
        .px(px(14.0))
        .py(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .rounded(px(14.0))
        .bg(p.bg_pane)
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
                        .child("Regular member uploads"),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child("Default permission for members joined via invite link."),
                ),
        )
        .child(btn)
}

/// Render the private invite links list with one-click create, copy, and revoke actions.
pub(super) fn render_invites_section(
    p: Palette,
    invites: &[RemoteInviteLink],
    busy: bool,
    on_create: UiCallback,
    on_copy: ArgCallback<String>,
    on_revoke: ArgCallback<String>,
) -> impl IntoElement {
    let copy_rc = std::rc::Rc::new(on_copy);
    let rev_rc = std::rc::Rc::new(on_revoke);
    let mut create_btn = div()
        .id("tg-acc-create-invite")
        .h(px(26.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(999.0))
        .bg(p.bg_pane)
        .border_1()
        .border_color(p.border_subtle)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if busy { p.text_muted } else { p.text_primary })
        .child(icon(IconName::Link, 11.5, p.text_secondary))
        .child("New link");
    if !busy {
        create_btn = create_btn
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_create(w, cx));
    }

    let mut sec = div().flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_secondary)
                    .child("Private invite links"),
            )
            .child(create_btn),
    );
    if invites.is_empty() {
        sec = sec.child(
            div()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(12.0))
                .bg(p.bg_pane)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child("No active invite links yet."),
        );
    } else {
        let mut list = div().flex().flex_col().gap(px(6.0));
        for (idx, inv) in invites.iter().enumerate() {
            let l_copy = inv.link.clone();
            let l_rev = inv.link.clone();
            let c_fn = copy_rc.clone();
            let r_fn = rev_rc.clone();
            let meta = match inv.usage_limit {
                Some(lim) => format!("{}/{} used", inv.usage, lim),
                None => format!("{} joined", inv.usage),
            };
            list = list.child(
                div()
                    .pl(px(12.0))
                    .pr(px(8.0))
                    .py(px(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .rounded(px(12.0))
                    .bg(p.bg_pane)
                    .border_1()
                    .border_color(p.border_subtle)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text_primary)
                                    .truncate()
                                    .child(inv.link.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child(meta),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink_0()
                            .child(small_icon_btn(
                                p,
                                SharedString::from(format!("tg-inv-cp-{idx}")),
                                IconName::Copy,
                                false,
                                move |w, cx| c_fn(l_copy.clone(), w, cx),
                            ))
                            .child(small_icon_btn(
                                p,
                                SharedString::from(format!("tg-inv-rv-{idx}")),
                                IconName::Trash,
                                busy,
                                move |w, cx| r_fn(l_rev.clone(), w, cx),
                            )),
                    ),
            );
        }
        sec = sec.child(list);
    }
    sec
}

/// Render the `@username` input paired with a Material You pill `Invite` button.
pub(super) fn render_invite_user_row(
    p: Palette,
    input: &Entity<InputState>,
    busy: bool,
    on_invite: UiCallback,
) -> impl IntoElement {
    let fg = if busy { p.text_muted } else { p.on_primary };
    let mut btn = div()
        .id("tg-acc-invite-btn")
        .h(px(34.0))
        .px(px(16.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .bg(if busy { p.bg_pill_idle } else { p.primary })
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(svg_icon(USER_PLUS_ICON_PATH, 14.0, fg))
        .child("Invite");
    if !busy {
        btn = btn
            .hover(move |s| s.opacity(0.92))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_invite(w, cx));
    }
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(div().flex_1().min_w(px(0.0)).child(Input::new(input)))
        .child(btn)
}
