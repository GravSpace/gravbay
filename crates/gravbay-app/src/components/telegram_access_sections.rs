//! Member list with circular initials avatars, tonal role pills, and icon buttons.

use gpui_kit::assets::IconName;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::{MemberRole, RemoteMember};

use crate::components::ArgCallback;
use crate::icons::icon;
use crate::theme::Palette;

pub(super) fn render_members_section(
    p: Palette,
    members: &[RemoteMember],
    can_manage: bool,
    busy: bool,
    on_set_role: ArgCallback<(i64, Option<i64>, MemberRole)>,
) -> impl IntoElement {
    let cb_rc = std::rc::Rc::new(on_set_role);
    let mut sec = div().flex().flex_col().gap(px(8.0)).child(
        div()
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_secondary)
            .child(format!("Members ({})", members.len())),
    );
    let mut list = div()
        .id("tg-acc-members-scroll")
        .max_h(px(220.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(6.0));
    if members.is_empty() {
        list = list.child(
            div()
                .px(px(12.0))
                .py(px(12.0))
                .rounded(px(12.0))
                .bg(p.bg_pane)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child("No member list available for this role."),
        );
    }
    for m in members {
        let can_edit_row = can_manage
            && !m.is_self
            && matches!(m.role, MemberRole::Contributor | MemberRole::ReadOnly);
        let subtitle = m
            .username
            .as_deref()
            .map(|u| format!("@{u}"))
            .unwrap_or_else(|| format!("ID {}", m.user_id));
        let mut right = div().flex().items_center().gap(px(6.0)).flex_shrink_0();
        if can_edit_row {
            let next_role = if m.role == MemberRole::Contributor {
                MemberRole::ReadOnly
            } else {
                MemberRole::Contributor
            };
            let btn_label = if m.role == MemberRole::Contributor {
                "Set read-only"
            } else {
                "Allow upload"
            };
            let cb_row = cb_rc.clone();
            let uid = m.user_id;
            let hash = m.access_hash;
            let mut toggle = div()
                .id(SharedString::from(format!("tg-mem-role-{uid}")))
                .h(px(24.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .rounded(px(999.0))
                .bg(p.bg_surface)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if busy { p.text_muted } else { p.text_secondary })
                .child(btn_label);
            if !busy {
                toggle = toggle
                    .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| cb_row((uid, hash, next_role), w, cx));
            }
            right = right.child(toggle);
        }
        right = right.child(member_role_pill(p, m.role));

        list = list.child(
            div()
                .px(px(12.0))
                .py(px(9.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .rounded(px(12.0))
                .bg(p.bg_pane)
                .border_1()
                .border_color(p.border_subtle)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(30.0))
                                .h(px(30.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(999.0))
                                .bg(p.secondary_container)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.on_secondary_container)
                                .child(member_initials(&m.display_name)),
                        )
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
                                        .child(if m.is_self {
                                            format!("{} (you)", m.display_name)
                                        } else {
                                            m.display_name.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(p.text_muted)
                                        .truncate()
                                        .child(subtitle),
                                ),
                        ),
                )
                .child(right),
        );
    }
    sec = sec.child(list);
    sec
}

pub(super) fn member_role_pill(p: Palette, role: MemberRole) -> impl IntoElement {
    let (bg, fg, border) = match role {
        MemberRole::Owner | MemberRole::Admin => (
            p.primary_container,
            p.on_primary_container,
            p.border_pill_active,
        ),
        MemberRole::Contributor => (
            p.secondary_container,
            p.on_secondary_container,
            p.border_subtle,
        ),
        MemberRole::ReadOnly => (p.bg_pill_idle, p.text_secondary, p.border_subtle),
    };
    div()
        .h(px(22.0))
        .px(px(9.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .rounded(px(999.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(role.label())
}

pub(super) fn small_icon_btn(
    p: Palette,
    id: SharedString,
    glyph: IconName,
    disabled: bool,
    on_click: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let mut el = div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(999.0))
        .bg(p.bg_surface)
        .border_1()
        .border_color(p.border_subtle)
        .child(icon(glyph, 12.0, p.text_secondary));
    if !disabled {
        el = el
            .hover(move |s| s.bg(p.bg_hover))
            .cursor_pointer()
            .on_click(move |_, w, cx| on_click(w, cx));
    } else {
        el = el.opacity(0.45);
    }
    el
}

/// Derive up to two uppercase initials from a member's display name.
pub(crate) fn member_initials(name: &str) -> String {
    let chars: Vec<char> = name
        .split_whitespace()
        .filter(|part| !part.is_empty() && *part != "-")
        .filter_map(|part| part.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect();
    if chars.is_empty() {
        "?".to_string()
    } else {
        chars
            .into_iter()
            .flat_map(|c| c.to_uppercase())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::member_initials;

    #[test]
    fn builds_clean_avatar_initials() {
        assert_eq!(member_initials("Rizal Muhamad H"), "RM");
        assert_eq!(member_initials("Alice"), "A");
        assert_eq!(member_initials("  -  "), "?");
    }
}
