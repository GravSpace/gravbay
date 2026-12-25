//! Interactive Telegram Drive sign-in modal (Phone -> OTP -> optional 2FA).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{div, px, Entity, FontWeight, IntoElement, ParentElement, SharedString, Styled};

use crate::components::modal_ui::{
    dialog_btn, field_row, modal_shell_svg, password_field_row, ModalHeader,
};
use crate::components::UiCallback;
use crate::icons::TELEGRAM_ICON_PATH;
use crate::motion::animate_spin_icon;
use crate::state::telegram::{TelegramAuthDraft, TelegramAuthStep};
use crate::theme::Palette;

/// Input entity shared by the active step in the Telegram login dialog.
pub struct TelegramLoginInputs {
    pub phone: Entity<InputState>,
    pub code: Entity<InputState>,
    pub password: Entity<InputState>,
}

/// Render the calm, step-based Telegram MTProto authentication modal.
pub fn render_telegram_login_modal(
    p: Palette,
    draft: &TelegramAuthDraft,
    inputs: &TelegramLoginInputs,
    reduce_motion: bool,
    on_submit: UiCallback,
    on_cancel: UiCallback,
) -> impl IntoElement {
    let active_step = draft.step_index();
    let step_bar = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .child(step_pill(p, "1 Phone", active_step == 1))
        .child(div().text_color(p.text_muted).child("·"))
        .child(step_pill(p, "2 Code", active_step == 2))
        .child(div().text_color(p.text_muted).child("·"))
        .child(step_pill(p, "3 2FA", active_step == 3));

    let (subtitle, field, action_label) = match draft.step {
        TelegramAuthStep::Phone => (
            "Enter your Telegram phone number with country code.",
            field_row(p, "Phone number (e.g. +62812...)", &inputs.phone).into_any_element(),
            if draft.busy {
                "Sending…"
            } else {
                "Send code"
            },
        ),
        TelegramAuthStep::Code => (
            "Enter the verification code sent to your Telegram app.",
            field_row(p, "Login code", &inputs.code).into_any_element(),
            if draft.busy {
                "Verifying…"
            } else {
                "Verify code"
            },
        ),
        TelegramAuthStep::Password2Fa => (
            "Two-step verification is enabled on this account.",
            password_field_row(p, "Cloud password (not stored)", &inputs.password)
                .into_any_element(),
            if draft.busy {
                "Signing in…"
            } else {
                "Sign in"
            },
        ),
    };

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(step_bar)
        .child(field);

    if let Some(err) = &draft.error {
        body = body.child(
            div()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.status_error)
                .text_size(px(11.5))
                .text_color(p.status_error)
                .child(SharedString::from(err.clone())),
        );
    }

    let primary = if draft.busy {
        div()
            .h(px(32.0))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(999.0))
            .bg(p.bg_pill_idle)
            .border_1()
            .border_color(p.border_subtle)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .child(animate_spin_icon(
                IconName::LoaderCircle,
                13.0,
                p.text_muted,
                "tg-login-spin",
                reduce_motion,
            ))
            .child(action_label)
            .into_any_element()
    } else {
        dialog_btn(p, "tg-login-submit", action_label, true, false, on_submit).into_any_element()
    };

    modal_shell_svg(
        p,
        ModalHeader {
            title: "Sign in to Telegram Drive",
            subtitle: Some(SharedString::from(subtitle)),
            glyph: None,
            icon_color: Some(p.text_primary),
            width: 440.0,
            reduce_motion,
            anim_id: "tg-login",
        },
        TELEGRAM_ICON_PATH,
        None,
        body,
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(dialog_btn(
                p,
                "tg-login-cancel",
                "Cancel",
                false,
                false,
                on_cancel,
            ))
            .child(primary),
    )
}

fn step_pill(p: Palette, label: &'static str, active: bool) -> impl IntoElement {
    div()
        .text_color(if active { p.text_primary } else { p.text_muted })
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .child(label)
}
