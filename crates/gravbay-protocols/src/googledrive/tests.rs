//! Unit tests for Google Drive OAuth PKCE helpers and API parsers.

use gravbay_core::SecretString;

use super::api::{escape_query, parse_quota};
use super::callback_page::render_callback_html_with_scope;
use super::auth::{
    build_authorize_url, build_authorize_url_for, generate_pkce, resolve_oauth_client_with,
    ResolvedOAuthClient, DRIVE_FULL_SCOPE, DRIVE_SCOPE,
};
use super::root_path::parse_root_segments;

#[test]
fn pkce_challenge_and_auth_url_are_well_formed() {
    let pkce = generate_pkce().expect("pkce");
    assert!(pkce.verifier.len() >= 43);
    assert!(!pkce.challenge.contains('='));
    assert!(!pkce.challenge.contains('+'));
    let url = build_authorize_url("my-client.apps.googleusercontent.com", "http://127.0.0.1:4321", &pkce);
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains("access_type=offline"));
    assert!(url.contains(&format!("state={}", pkce.state)));
    assert_eq!(DRIVE_SCOPE, "https://www.googleapis.com/auth/drive.file");
    assert_eq!(DRIVE_FULL_SCOPE, "https://www.googleapis.com/auth/drive");
    let full_url = build_authorize_url_for(
        "my-client.apps.googleusercontent.com",
        "http://127.0.0.1:4321",
        &pkce,
        true,
    );
    assert!(full_url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive&"));
}

#[test]
fn parses_drive_root_segments_including_my_drive_root() {
    assert_eq!(parse_root_segments(""), vec!["gravbay"]);
    assert_eq!(parse_root_segments("   "), vec!["gravbay"]);
    assert!(parse_root_segments("/").is_empty());
    assert!(parse_root_segments("///").is_empty());
    assert!(parse_root_segments("\\").is_empty());
    assert_eq!(parse_root_segments("/gravbay/"), vec!["gravbay"]);
    assert_eq!(parse_root_segments("Work/Backups"), vec!["Work", "Backups"]);
    assert_eq!(
        parse_root_segments(" /Work/temp/../Backups\\2026/ "),
        vec!["Work", "Backups", "2026"]
    );
}

#[test]
fn resolves_custom_builtin_and_missing_oauth_clients() {
    let builtin = ResolvedOAuthClient {
        client_id: "builtin.apps.googleusercontent.com".to_string(),
        client_secret: Some(SecretString::new("builtin-sec".to_string())),
        is_builtin: true,
    };
    let custom_sec = SecretString::new("custom-sec".to_string());
    let custom = resolve_oauth_client_with(
        "  custom.apps.googleusercontent.com  ",
        Some(&custom_sec),
        Some(builtin.clone()),
    )
    .expect("custom overrides builtin");
    assert_eq!(custom.client_id, "custom.apps.googleusercontent.com");
    assert!(!custom.is_builtin);
    assert_eq!(
        custom.client_secret.as_ref().map(SecretString::expose_secret),
        Some("custom-sec")
    );

    let fallback = resolve_oauth_client_with("   ", None, Some(builtin)).expect("builtin fallback");
    assert_eq!(fallback.client_id, "builtin.apps.googleusercontent.com");
    assert!(fallback.is_builtin);

    let err = resolve_oauth_client_with("", None, None);
    assert!(err.is_err());
}

#[test]
fn escapes_drive_query_and_parses_quota() {
    assert_eq!(escape_query("O'Reilly\\docs"), "O\\'Reilly\\\\docs");
    let q = parse_quota(r#"{"storageQuota":{"limit":"16106127360","usage":"4096"}}"#).expect("quota");
    assert_eq!(q.limit_bytes, Some(16_106_127_360));
    assert_eq!(q.used_bytes, Some(4096));
}

#[test]
fn callback_page_renders_success_and_escapes_errors() {
    let ok_html = render_callback_html_with_scope(true, None, "drive.file");
    assert!(ok_html.contains("<!doctype html>"));
    assert!(ok_html.contains("Google Drive connected"));
    assert!(ok_html.contains("drive.file"));
    assert!(ok_html.contains("prefers-color-scheme: dark"));
    assert!(ok_html.contains("gravbay"));
    assert!(!ok_html.contains("<script"));

    let denied_html = render_callback_html_with_scope(false, Some("access_denied"), "drive.file");
    assert!(denied_html.contains("Authorization failed"));
    assert!(denied_html.contains("canceled"));
    assert!(denied_html.contains("access_denied"));

    let xss_html = render_callback_html_with_scope(
        false,
        Some("<script>alert(1)</script>"),
        "drive.file",
    );
    assert!(!xss_html.contains("<script>"));
    assert!(xss_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

    let full_html = render_callback_html_with_scope(true, None, "drive");
    assert!(full_html.contains("Google Drive (drive)"));
}
