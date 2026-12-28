//! Google OAuth 2.0 PKCE helper, loopback redirect listener, and token refresh.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gravbay_core::{CoreError, CoreResult, SecretString};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
/// Non-sensitive Drive scope lets Gravbay manage files and folders it creates
/// without requiring restricted-scope CASA verification for public releases.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// Restricted full Drive scope allows reading pre-existing folders created outside Gravbay.
pub const DRIVE_FULL_SCOPE: &str = "https://www.googleapis.com/auth/drive";

/// Return the Google OAuth scope string for the requested access mode.
#[must_use]
pub const fn drive_scope(full_access: bool) -> &'static str {
    if full_access {
        DRIVE_FULL_SCOPE
    } else {
        DRIVE_SCOPE
    }
}

/// Short human-readable label for the selected OAuth scope.
#[must_use]
pub const fn drive_scope_label(full_access: bool) -> &'static str {
    if full_access {
        "drive"
    } else {
        "drive.file"
    }
}

/// Resolved Google OAuth Desktop App credentials (custom override or built-in default).
#[derive(Clone)]
pub struct ResolvedOAuthClient {
    /// OAuth 2.0 Client ID (`*.apps.googleusercontent.com`).
    pub client_id: String,
    /// Optional OAuth 2.0 Client Secret (Desktop App clients in Google Cloud may include one).
    pub client_secret: Option<SecretString>,
    /// `true` when resolved from compile-time or runtime built-in environment defaults.
    pub is_builtin: bool,
}

fn env_non_empty(compile_time: Option<&str>, key: &str) -> Option<String> {
    if let Some(val) = compile_time.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(val.to_string());
    }
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Return the built-in Desktop App OAuth client from compile-time `option_env!`
/// or runtime environment variables (`GRAVBAY_GOOGLE_CLIENT_ID` / `_SECRET`).
#[must_use]
pub fn builtin_oauth_client() -> Option<ResolvedOAuthClient> {
    let client_id = env_non_empty(
        option_env!("GRAVBAY_GOOGLE_CLIENT_ID"),
        "GRAVBAY_GOOGLE_CLIENT_ID",
    )?;
    let client_secret = env_non_empty(
        option_env!("GRAVBAY_GOOGLE_CLIENT_SECRET"),
        "GRAVBAY_GOOGLE_CLIENT_SECRET",
    )
    .map(SecretString::new);
    Some(ResolvedOAuthClient {
        client_id,
        client_secret,
        is_builtin: true,
    })
}

/// Return `true` when this build or environment supplies a built-in Google OAuth client.
#[must_use]
pub fn has_builtin_oauth_client() -> bool {
    builtin_oauth_client().is_some()
}

pub(crate) fn resolve_oauth_client_with(
    custom_id: &str,
    custom_secret: Option<&SecretString>,
    builtin: Option<ResolvedOAuthClient>,
) -> CoreResult<ResolvedOAuthClient> {
    let trimmed = custom_id.trim();
    if !trimmed.is_empty() {
        return Ok(ResolvedOAuthClient {
            client_id: trimmed.to_string(),
            client_secret: custom_secret
                .filter(|s| !s.expose_secret().is_empty())
                .cloned(),
            is_builtin: false,
        });
    }
    builtin.ok_or_else(|| CoreError::Config {
        message: "Google OAuth Client ID is not configured. Open Use custom OAuth client or set GRAVBAY_GOOGLE_CLIENT_ID.".to_string(),
    })
}

/// Resolve custom OAuth credentials if provided, otherwise fall back to the built-in client.
pub fn resolve_oauth_client(
    custom_id: &str,
    custom_secret: Option<&SecretString>,
) -> CoreResult<ResolvedOAuthClient> {
    resolve_oauth_client_with(custom_id, custom_secret, builtin_oauth_client())
}

/// Generated PKCE verifier/challenge pair plus CSRF `state`.
#[derive(Debug, Clone)]
pub struct PkceChallenge {
    /// High-entropy secret verifier sent only during the token exchange.
    pub verifier: String,
    /// Base64url-encoded SHA-256 hash of `verifier`.
    pub challenge: String,
    /// Random CSRF state token checked on the OAuth callback.
    pub state: String,
}

/// Token response returned by Google's OAuth 2.0 token endpoint.
#[derive(Debug, Clone, Deserialize)]
pub struct GoogleTokenResponse {
    /// Short-lived bearer access token.
    pub access_token: String,
    /// Lifetime of `access_token` in seconds.
    #[serde(default = "default_expires")]
    pub expires_in: u64,
    /// Long-lived refresh token (returned on first consent).
    #[serde(default)]
    pub refresh_token: Option<String>,
}

fn default_expires() -> u64 {
    3600
}

fn random_b64url(len: usize) -> CoreResult<String> {
    let mut buf = vec![0_u8; len];
    getrandom::fill(&mut buf).map_err(|e| CoreError::Connection {
        message: format!("failed to generate OAuth entropy: {e}"),
    })?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Generate a fresh PKCE S256 challenge and CSRF state token.
pub fn generate_pkce() -> CoreResult<PkceChallenge> {
    let verifier = random_b64url(48)?;
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);
    let state = random_b64url(16)?;
    Ok(PkceChallenge {
        verifier,
        challenge,
        state,
    })
}

fn url_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// Build the Google OAuth 2.0 authorization URL using the default `drive.file` scope.
#[must_use]
pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    pkce: &PkceChallenge,
) -> String {
    build_authorize_url_for(client_id, redirect_uri, pkce, false)
}

/// Build the Google OAuth 2.0 authorization URL for either `drive.file` or full `drive` scope.
#[must_use]
pub fn build_authorize_url_for(
    client_id: &str,
    redirect_uri: &str,
    pkce: &PkceChallenge,
    full_access: bool,
) -> String {
    format!(
        "{AUTH_ENDPOINT}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256&state={}",
        url_encode(client_id.trim()),
        url_encode(redirect_uri),
        url_encode(drive_scope(full_access)),
        url_encode(&pkce.challenge),
        url_encode(&pkce.state),
    )
}

/// Wait for a single OAuth redirect on `listener`, verify `state`, and return the `code`.
pub async fn run_loopback_callback(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> CoreResult<String> {
    run_loopback_callback_for(listener, expected_state, timeout, false).await
}

/// Wait for a single OAuth redirect and render the requested scope label on the callback page.
pub async fn run_loopback_callback_for(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
    full_access: bool,
) -> CoreResult<String> {
    let (mut socket, _) = tokio::time::timeout(timeout, listener.accept())
        .await
        .map_err(|_| CoreError::Connection {
            message: "Google OAuth login timed out waiting for browser redirect.".to_string(),
        })?
        .map_err(|e| CoreError::Connection {
            message: format!("OAuth callback listener failed: {e}"),
        })?;

    let mut buf = vec![0_u8; 4096];
    let n = socket.read(&mut buf).await.unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let target = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");

    let mut code = None;
    let mut state = None;
    let mut oauth_err = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let decoded = percent_decode(v);
        match k {
            "code" => code = Some(decoded),
            "state" => state = Some(decoded),
            "error" => oauth_err = Some(decoded),
            _ => {}
        }
    }

    let ok = oauth_err.is_none() && code.is_some() && state.as_deref() == Some(expected_state);
    let error_code = if ok {
        None
    } else if let Some(err) = oauth_err.as_deref() {
        Some(err)
    } else if state.as_deref() != Some(expected_state) {
        Some("state_mismatch")
    } else {
        Some("missing_code")
    };
    let body = super::callback_page::render_callback_html_with_scope(
        ok,
        error_code,
        drive_scope_label(full_access),
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(resp.as_bytes()).await;
    let _ = socket.flush().await;

    if let Some(err) = oauth_err {
        return Err(CoreError::AuthFailed {
            target: "Google Drive".to_string(),
            reason: format!("OAuth error: {err}"),
        });
    }
    if state.as_deref() != Some(expected_state) {
        return Err(CoreError::AuthFailed {
            target: "Google Drive".to_string(),
            reason: "OAuth state mismatch.".to_string(),
        });
    }
    code.ok_or_else(|| CoreError::AuthFailed {
        target: "Google Drive".to_string(),
        reason: "OAuth redirect did not include an authorization code.".to_string(),
    })
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Exchange an authorization code + PKCE verifier for access and refresh tokens.
pub async fn exchange_code_for_tokens(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: Option<&SecretString>,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> CoreResult<GoogleTokenResponse> {
    let mut params = vec![
        ("client_id", client_id.trim().to_string()),
        ("code", code.trim().to_string()),
        ("code_verifier", verifier.to_string()),
        ("grant_type", "authorization_code".to_string()),
        ("redirect_uri", redirect_uri.to_string()),
    ];
    if let Some(sec) = client_secret {
        if !sec.expose_secret().is_empty() {
            params.push(("client_secret", sec.expose_secret().to_string()));
        }
    }
    let resp = http
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Google token request failed: {e}"),
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(CoreError::AuthFailed {
            target: "Google Drive".to_string(),
            reason: format!("token exchange returned HTTP {status}: {text}"),
        });
    }
    serde_json::from_str::<GoogleTokenResponse>(&text).map_err(|e| CoreError::Connection {
        message: format!("invalid Google token JSON: {e}"),
    })
}

/// Refresh an expired Google OAuth access token using the stored refresh token.
pub async fn refresh_access_token(
    http: &reqwest::Client,
    client_id: &str,
    client_secret: Option<&SecretString>,
    refresh_token: &SecretString,
) -> CoreResult<GoogleTokenResponse> {
    let mut params = vec![
        ("client_id", client_id.trim().to_string()),
        ("refresh_token", refresh_token.expose_secret().to_string()),
        ("grant_type", "refresh_token".to_string()),
    ];
    if let Some(sec) = client_secret {
        if !sec.expose_secret().is_empty() {
            params.push(("client_secret", sec.expose_secret().to_string()));
        }
    }
    let resp = http
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Google token refresh failed: {e}"),
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(CoreError::AuthFailed {
            target: "Google Drive".to_string(),
            reason: format!("token refresh returned HTTP {status}: {text}"),
        });
    }
    serde_json::from_str::<GoogleTokenResponse>(&text).map_err(|e| CoreError::Connection {
        message: format!("invalid Google refresh token JSON: {e}"),
    })
}
