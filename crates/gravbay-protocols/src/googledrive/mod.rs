//! Google Drive cloud storage backend (OAuth 2.0 PKCE + Drive API v3).

pub mod auth;
mod api;
mod callback_page;
mod client;
mod root_path;
mod transfer;

pub use auth::{
    build_authorize_url, build_authorize_url_for, builtin_oauth_client, drive_scope,
    exchange_code_for_tokens, generate_pkce, has_builtin_oauth_client, refresh_access_token,
    resolve_oauth_client, run_loopback_callback, run_loopback_callback_for, GoogleTokenResponse,
    PkceChallenge, ResolvedOAuthClient, DRIVE_FULL_SCOPE, DRIVE_SCOPE,
};
pub use client::GoogleDriveClient;

/// OAuth 2.0 secrets loaded from the OS keychain for a Google Drive bookmark.
#[derive(Clone, Default)]
pub struct GoogleOAuthCredentials {
    /// Optional OAuth client secret (Desktop App clients in Google Cloud may include one).
    pub client_secret: Option<gravbay_core::SecretString>,
    /// Long-lived OAuth refresh token obtained via interactive PKCE login.
    pub refresh_token: Option<gravbay_core::SecretString>,
}

#[cfg(test)]
mod tests;
