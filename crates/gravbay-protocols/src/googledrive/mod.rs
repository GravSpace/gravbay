//! Google Drive cloud storage backend (OAuth 2.0 PKCE + Drive API v3).

pub mod auth;
mod api;
mod callback_page;
mod client;
mod transfer;

pub use auth::{
    build_authorize_url, builtin_oauth_client, exchange_code_for_tokens, generate_pkce,
    has_builtin_oauth_client, refresh_access_token, resolve_oauth_client, run_loopback_callback,
    GoogleTokenResponse, PkceChallenge, ResolvedOAuthClient,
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
