//! S3 SDK client builder and bookmark configuration helper.

use aws_credential_types::Credentials;
use aws_sdk_s3::config::{BehaviorVersion, Region};
use aws_sdk_s3::Client;
use gravbay_core::{AuthMethod, Bookmark, SecretString};

/// Build an `aws_sdk_s3::Client` and optional pinned bucket name from a Gravbay bookmark.
pub(crate) fn build_s3_client(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
) -> (Client, Option<String>) {
    let bucket = bookmark
        .bucket
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_string);

    let access_key = match &bookmark.auth {
        AuthMethod::S3AccessKey { access_key_id } => access_key_id.trim(),
        _ => bookmark.username.trim(),
    };
    let secret_key = secret.map(|s| s.expose_secret()).unwrap_or("");
    let creds = Credentials::new(access_key, secret_key, None, None, "gravbay-keyring");

    let region = bookmark
        .region
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .unwrap_or("us-east-1")
        .to_string();

    let mut cfg = aws_sdk_s3::config::Builder::new()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new(region))
        .credentials_provider(creds)
        .force_path_style(bookmark.force_path_style);

    let endpoint = bookmark
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_string)
        .or_else(|| {
            let host = bookmark.host.trim();
            (!host.is_empty()).then(|| {
                if host.starts_with("http://") || host.starts_with("https://") {
                    host.to_string()
                } else {
                    let scheme = if bookmark.tls_enabled() {
                        "https"
                    } else {
                        "http"
                    };
                    format!("{scheme}://{host}:{}", bookmark.port)
                }
            })
        });
    if let Some(ep) = endpoint {
        cfg = cfg.endpoint_url(ep);
    }

    (Client::from_conf(cfg.build()), bucket)
}
