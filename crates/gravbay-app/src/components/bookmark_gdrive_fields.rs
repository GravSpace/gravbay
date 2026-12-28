//! Google Drive OAuth 2.0 form fields rendered inside the Bookmark modal.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    div, px, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled,
};

use crate::components::modal_ui::{checkbox_card, field_row, password_field_row};
use crate::components::UiCallback;
use crate::icons::icon;
use crate::theme::Palette;

fn oauth_session_card(
    p: Palette,
    signing_in: bool,
    has_refresh_token: bool,
    on_sign_in: UiCallback,
) -> impl IntoElement {
    let status_text = if signing_in {
        "Waiting for browser consent…"
    } else if has_refresh_token {
        "Connected — refresh token saved in OS keychain"
    } else {
        "Not signed in yet — click Sign in with Google"
    };
    let status_color = if has_refresh_token && !signing_in {
        p.status_success
    } else {
        p.text_muted
    };

    div()
        .p(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .rounded(px(12.0))
        .bg(p.bg_input)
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
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child("Google OAuth Session"),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(status_color)
                        .truncate()
                        .child(status_text),
                ),
        )
        .child(
            div()
                .id("gd-signin-btn")
                .h(px(30.0))
                .px(px(12.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(999.0))
                .bg(if signing_in {
                    p.bg_selected
                } else {
                    p.primary_container
                })
                .cursor_pointer()
                .hover(move |s| s.opacity(0.92))
                .on_click(move |_, w, cx| {
                    if !signing_in {
                        on_sign_in(w, cx);
                    }
                })
                .child(icon(
                    IconName::ExternalLink,
                    13.0,
                    if signing_in {
                        p.text_muted
                    } else {
                        p.on_primary_container
                    },
                ))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if signing_in {
                            p.text_muted
                        } else {
                            p.on_primary_container
                        })
                        .child(if signing_in {
                            "Signing in…"
                        } else if has_refresh_token {
                            "Re-authorize"
                        } else {
                            "Sign in with Google"
                        }),
                ),
        )
}

fn full_access_section(
    p: Palette,
    full_access: bool,
    on_toggle_full_access: UiCallback,
) -> impl IntoElement {
    let hint = if full_access {
        "Full drive scope — click Re-authorize after changing (may need Google verification for public apps)"
    } else {
        "drive.file only sees folders created by Gravbay · enable above to read existing folders"
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(checkbox_card(
            p,
            "gd-full-access",
            "Access existing Drive folders (full drive scope)",
            full_access,
            on_toggle_full_access,
        ))
        .child(div().text_size(px(10.0)).text_color(p.text_muted).child(hint))
}

/// Render OAuth configuration fields and the browser sign-in trigger for Google Drive.
#[allow(clippy::too_many_arguments)]
pub fn render_google_drive_fields(
    p: Palette,
    client_id: &Entity<InputState>,
    client_secret: &Entity<InputState>,
    root_folder: &Entity<InputState>,
    has_builtin: bool,
    use_custom_oauth: bool,
    full_access: bool,
    signing_in: bool,
    has_refresh_token: bool,
    on_toggle_custom: UiCallback,
    on_toggle_full_access: UiCallback,
    on_sign_in: UiCallback,
) -> impl IntoElement {
    let show_custom = use_custom_oauth || !has_builtin;
    let mut col = div().flex().flex_col().gap(px(10.0));

    if has_builtin {
        col = col
            .child(oauth_session_card(p, signing_in, has_refresh_token, on_sign_in))
            .child(field_row(
                p,
                "Drive root folder (blank = gravbay, / = My Drive)",
                root_folder,
            ))
            .child(full_access_section(p, full_access, on_toggle_full_access))
            .child(
                div()
                    .id("gd-toggle-custom-oauth")
                    .pt(px(2.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .hover(move |s| s.opacity(0.85))
                    .on_click(move |_, w, cx| on_toggle_custom(w, cx))
                    .child(icon(
                        if show_custom {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        12.0,
                        p.text_muted,
                    ))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.text_muted)
                            .child("Use custom OAuth client (optional)"),
                    ),
            );
        if show_custom {
            col = col
                .child(field_row(
                    p,
                    "Google OAuth Client ID (Desktop App)",
                    client_id,
                ))
                .child(password_field_row(
                    p,
                    "Client Secret (optional · OS keychain)",
                    client_secret,
                ));
        }
    } else {
        col = col
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.text_muted)
                    .child(
                        "No built-in OAuth client in this build — enter your Desktop App Client ID or set GRAVBAY_GOOGLE_CLIENT_ID.",
                    ),
            )
            .child(field_row(
                p,
                "Google OAuth Client ID (Desktop App)",
                client_id,
            ))
            .child(password_field_row(
                p,
                "Client Secret (optional · OS keychain)",
                client_secret,
            ))
            .child(field_row(
                p,
                "Drive root folder (blank = gravbay, / = My Drive)",
                root_folder,
            ))
            .child(full_access_section(p, full_access, on_toggle_full_access))
            .child(oauth_session_card(p, signing_in, has_refresh_token, on_sign_in));
    }

    col
}
