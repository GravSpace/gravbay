//! Root-level S3 bucket listing and path routing when no bucket is pinned on a bookmark.

use aws_sdk_s3::Client;
use chrono::{DateTime, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};

use super::error::map_s3_err;

/// Split a virtual `RemotePath` into `(bucket, inner_path)`.
///
/// Returns `Ok(None)` when operating in root-bucket mode (`fixed_bucket` is `None`)
/// and `path` is `/`.
pub(crate) fn resolve_bucket_and_path(
    fixed_bucket: Option<&str>,
    path: &RemotePath,
) -> CoreResult<Option<(String, RemotePath)>> {
    if let Some(bucket) = fixed_bucket {
        return Ok(Some((bucket.to_string(), path.clone())));
    }
    let trimmed = path.as_str().trim_start_matches('/');
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (bucket, rest) = match trimmed.split_once('/') {
        Some((b, r)) => (b, r),
        None => (trimmed, ""),
    };
    if bucket.is_empty() {
        return Ok(None);
    }
    let inner = if rest.is_empty() {
        RemotePath::root()
    } else {
        RemotePath::parse(&format!("/{rest}"))?
    };
    Ok(Some((bucket.to_string(), inner)))
}

/// Resolve `(bucket, inner_path)` for operations that require a concrete bucket.
pub(crate) fn require_bucket_and_path(
    fixed_bucket: Option<&str>,
    path: &RemotePath,
    op: &'static str,
) -> CoreResult<(String, RemotePath)> {
    resolve_bucket_and_path(fixed_bucket, path)?.ok_or(CoreError::Unsupported {
        operation: op,
        protocol: "S3 (open a bucket folder first)",
    })
}

/// Re-attach `/<bucket>` to a bucket-relative path when in root-bucket mode.
pub(crate) fn attach_bucket_prefix(
    bucket: &str,
    fixed_bucket: Option<&str>,
    inner: RemotePath,
) -> RemotePath {
    if fixed_bucket.is_some() {
        return inner;
    }
    let full = if inner.is_root() {
        format!("/{bucket}")
    } else {
        format!("/{bucket}{}", inner.as_str())
    };
    RemotePath::parse(&full).unwrap_or(inner)
}

/// List all accessible S3 buckets as top-level directories (`/<bucket>`).
pub(crate) async fn list_all_buckets(client: &Client) -> CoreResult<Vec<RemoteEntry>> {
    let out = client
        .list_buckets()
        .send()
        .await
        .map_err(|e| map_s3_err("/", e))?;
    let mut entries = Vec::new();
    for b in out.buckets() {
        let Some(name) = b.name().filter(|n| !n.is_empty()) else {
            continue;
        };
        let Ok(path) = RemotePath::parse(&format!("/{name}")) else {
            continue;
        };
        let modified = b
            .creation_date()
            .and_then(|dt| DateTime::<Utc>::from_timestamp(dt.secs(), dt.subsec_nanos()));
        entries.push(RemoteEntry {
            name: name.to_string(),
            path,
            kind: EntryKind::Directory,
            size: None,
            modified,
            permissions: None,
            owner: None,
        });
    }
    Ok(entries)
}

/// Paginate all object keys under `prefix` within `bucket`.
pub(crate) async fn list_all_keys(
    client: &Client,
    bucket: &str,
    prefix: &str,
) -> CoreResult<Vec<String>> {
    let mut keys = Vec::new();
    let mut token: Option<String> = None;
    loop {
        let mut req = client.list_objects_v2().bucket(bucket).prefix(prefix);
        if let Some(tok) = token.take() {
            req = req.continuation_token(tok);
        }
        let out = req.send().await.map_err(|e| map_s3_err(bucket, e))?;
        for obj in out.contents() {
            if let Some(k) = obj.key() {
                keys.push(k.to_string());
            }
        }
        if out.is_truncated() == Some(true) {
            match out.next_continuation_token() {
                Some(next) if !next.is_empty() => token = Some(next.to_string()),
                _ => break,
            }
        } else {
            break;
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_fixed_and_root_bucket_paths() {
        let root = RemotePath::root();
        let nested = RemotePath::parse("/my-bucket/assets/a.png").expect("valid");
        let bucket_only = RemotePath::parse("/my-bucket").expect("valid");

        assert_eq!(
            resolve_bucket_and_path(Some("pinned"), &nested).expect("ok"),
            Some(("pinned".to_string(), nested.clone()))
        );
        assert_eq!(resolve_bucket_and_path(None, &root).expect("ok"), None);
        assert_eq!(
            resolve_bucket_and_path(None, &bucket_only).expect("ok"),
            Some(("my-bucket".to_string(), RemotePath::root()))
        );
        assert_eq!(
            resolve_bucket_and_path(None, &nested).expect("ok"),
            Some((
                "my-bucket".to_string(),
                RemotePath::parse("/assets/a.png").expect("valid")
            ))
        );
        assert_eq!(
            attach_bucket_prefix("my-bucket", None, RemotePath::parse("/x").expect("valid"))
                .as_str(),
            "/my-bucket/x"
        );
        assert_eq!(
            attach_bucket_prefix("my-bucket", Some("my-bucket"), RemotePath::parse("/x").expect("valid"))
                .as_str(),
            "/x"
        );
    }
}
