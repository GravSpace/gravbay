//! Structured S3 error formatting and HTTP 416 (`InvalidRange`) detection.

use aws_sdk_s3::config::http::HttpResponse;
use aws_sdk_s3::error::{DisplayErrorContext, ProvideErrorMetadata, SdkError};
use gravbay_core::CoreError;

/// Return `true` when an S3 `GetObject` error indicates HTTP 416 / `InvalidRange` (EOF).
pub(crate) fn is_invalid_range<E>(err: &SdkError<E, HttpResponse>) -> bool
where
    E: ProvideErrorMetadata,
{
    if let Some(code) = err.as_service_error().and_then(ProvideErrorMetadata::code) {
        if code == "InvalidRange" {
            return true;
        }
    }
    err.raw_response()
        .is_some_and(|resp| resp.status().as_u16() == 416)
}

/// Format an AWS SDK error with its real service code/message instead of `"service error"`.
pub(crate) fn format_sdk_error<E, R>(err: &SdkError<E, R>) -> String
where
    E: std::error::Error + ProvideErrorMetadata + 'static,
    R: std::fmt::Debug,
{
    if let Some(svc) = err.as_service_error() {
        return format_service_meta(svc.code(), svc.message(), svc);
    }
    DisplayErrorContext(err).to_string()
}

/// Map an S3 SDK error to a structured [`CoreError`] with actionable details.
pub(crate) fn map_s3_err<E, R>(target: &str, err: SdkError<E, R>) -> CoreError
where
    E: std::error::Error + ProvideErrorMetadata + 'static,
    R: std::fmt::Debug,
{
    let code = err.as_service_error().and_then(ProvideErrorMetadata::code);
    let detail = format_sdk_error(&err);
    map_s3_code_detail(target, code, detail)
}

fn format_service_meta(
    code: Option<&str>,
    message: Option<&str>,
    fallback: &dyn std::fmt::Display,
) -> String {
    match (code, message) {
        (Some(c), Some(m)) if !m.trim().is_empty() => format!("{c}: {m}"),
        (Some(c), _) => c.to_string(),
        (None, Some(m)) if !m.trim().is_empty() => m.to_string(),
        _ => fallback.to_string(),
    }
}

fn map_s3_code_detail(target: &str, code: Option<&str>, detail: String) -> CoreError {
    match code {
        Some("NoSuchKey" | "NotFound" | "NoSuchBucket") => CoreError::NotFound {
            path: target.to_string(),
        },
        Some("AccessDenied" | "InvalidAccessKeyId" | "SignatureDoesNotMatch") => {
            CoreError::AuthFailed {
                target: target.to_string(),
                reason: detail,
            }
        }
        _ => CoreError::Connection {
            message: format!("S3 error for {target}: {detail}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_service_codes_to_core_errors() {
        let not_found = map_s3_code_detail("/a.txt", Some("NoSuchKey"), "missing".to_string());
        assert!(matches!(not_found, CoreError::NotFound { .. }));

        let denied = map_s3_code_detail("/a.txt", Some("AccessDenied"), "forbidden".to_string());
        assert!(matches!(denied, CoreError::AuthFailed { .. }));

        let other = map_s3_code_detail(
            "/a.txt",
            Some("InvalidRange"),
            "InvalidRange: Requested range not satisfiable".to_string(),
        );
        match other {
            CoreError::Connection { message } => {
                assert!(message.contains("InvalidRange"));
                assert!(!message.contains("service error"));
            }
            _ => panic!("expected connection error"),
        }
    }

    #[test]
    fn formats_code_and_message_cleanly() {
        assert_eq!(
            format_service_meta(Some("InvalidRange"), Some("bad range"), &"service error"),
            "InvalidRange: bad range"
        );
        assert_eq!(
            format_service_meta(Some("AccessDenied"), None, &"service error"),
            "AccessDenied"
        );
        assert_eq!(
            format_service_meta(None, None, &"fallback detail"),
            "fallback detail"
        );
    }
}
