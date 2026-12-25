//! Telegram Drive form section extracted from `bookmark_modal.rs`.

use gpui_kit::component::input::InputState;
use gpui_kit::{div, px, Entity, IntoElement, ParentElement, Styled};

use crate::components::modal_ui::{field_row, password_field_row};
use crate::theme::Palette;

/// Render compact Telegram MTProto bookmark fields (quiet monochrome chrome).
pub(super) fn render_telegram_fields(
    p: Palette,
    api_id: &Entity<InputState>,
    api_hash: &Entity<InputState>,
    chat_id: &Entity<InputState>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(div().w(px(150.0)).child(field_row(p, "API ID", api_id)))
                .child(div().flex_1().child(field_row(
                    p,
                    "Channel ID (blank = Gravbay Drive)",
                    chat_id,
                ))),
        )
        .child(password_field_row(p, "API Hash (OS keychain)", api_hash))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child("Get API ID and API Hash at my.telegram.org. Sign-in uses phone, OTP, and optional 2FA."),
        )
}
