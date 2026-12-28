//! S3/MinIO recursive deletion (with partial-error checks and fallback) and prefix directory search.

use std::collections::BTreeSet;
use std::time::Duration;

use aws_sdk_s3::error::ProvideErrorMetadata;
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::types::{Delete, ObjectIdentifier};
use aws_sdk_s3::Client;
use gravbay_core::{CoreError, CoreResult, RemotePath};

use super::error::map_s3_err;
use super::keys::{copy_source, key_to_path, path_to_key, path_to_prefix};

const MAX_PARALLEL_COPIES: usize = 8;

/// Copy all S3 objects under `from_prefix` to `to_prefix` with bounded concurrency.
pub(crate) async fn copy_s3_prefix_parallel(
    client: &Client,
    bucket: &str,
    from_prefix: &str,
    to_prefix: &str,
    keys: Vec<String>,
) -> CoreResult<()> {
    let mut set = tokio::task::JoinSet::new();
    for key in keys {
        if set.len() >= MAX_PARALLEL_COPIES {
            await_copy_task(&mut set).await?;
        }
        let suffix = key.strip_prefix(from_prefix).unwrap_or(&key);
        let dest_key = format!("{to_prefix}{suffix}");
        let client_c = client.clone();
        let bucket_c = bucket.to_string();
        let source = copy_source(bucket, &key);
        set.spawn(async move {
            client_c
                .copy_object()
                .bucket(&bucket_c)
                .copy_source(source)
                .key(&dest_key)
                .send()
                .await
                .map_err(|e| map_s3_err(&key, e))?;
            Ok::<(), CoreError>(())
        });
    }
    while !set.is_empty() {
        await_copy_task(&mut set).await?;
    }
    Ok(())
}

async fn await_copy_task(set: &mut tokio::task::JoinSet<CoreResult<()>>) -> CoreResult<()> {
    match set.join_next().await {
        Some(Ok(res)) => res,
        Some(Err(err)) => Err(CoreError::Connection {
            message: format!("S3 copy task failed: {err}"),
        }),
        None => Ok(()),
    }
}

const MAX_SEARCH_SCANNED_KEYS: usize = 5_000;
const MIN_PRESIGN_TTL_SECS: u64 = 60;
const MAX_PRESIGN_TTL_SECS: u64 = 604_800; // 7 days

/// Clamp requested presigned URL TTL to the S3 SigV4 valid range (60s..=7d).
pub(crate) fn clamp_presign_ttl(ttl_secs: u64) -> Duration {
    Duration::from_secs(ttl_secs.clamp(MIN_PRESIGN_TTL_SECS, MAX_PRESIGN_TTL_SECS))
}

/// Generate a SigV4 pre-signed GET URL for an S3/MinIO object.
pub(crate) async fn presign_s3_get(
    client: &Client,
    bucket: &str,
    path: &RemotePath,
    ttl_secs: u64,
) -> CoreResult<String> {
    let config = PresigningConfig::expires_in(clamp_presign_ttl(ttl_secs)).map_err(|e| {
        CoreError::Connection {
            message: format!("invalid presign expiry: {e}"),
        }
    })?;
    let presigned = client
        .get_object()
        .bucket(bucket)
        .key(path_to_key(path))
        .presigned(config)
        .await
        .map_err(|e| map_s3_err(path.as_str(), e))?;
    Ok(presigned.uri().to_string())
}

/// Sort S3 keys deepest-first (files before directory markers at each level) and include `marker`.
pub(crate) fn prepare_delete_keys(mut keys: Vec<String>, marker: &str) -> Vec<String> {
    if !marker.is_empty() && !keys.iter().any(|k| k == marker) {
        keys.push(marker.to_string());
    }
    keys.sort_by(|a, b| {
        let a_depth = a.trim_end_matches('/').matches('/').count();
        let b_depth = b.trim_end_matches('/').matches('/').count();
        let a_is_file = !a.ends_with('/');
        let b_is_file = !b.ends_with('/');
        b_depth
            .cmp(&a_depth)
            .then_with(|| b_is_file.cmp(&a_is_file))
            .then_with(|| b.len().cmp(&a.len()))
            .then_with(|| b.cmp(a))
    });
    keys.dedup();
    keys
}

/// Delete all `keys` belonging to a directory on S3/MinIO, verifying partial errors.
///
/// Deletes deepest keys first (children before folder markers), never silently drops
/// marker deletion errors, falls back to per-object `delete_object` when a server rejects
/// batch `delete_objects`, and runs a final verification pass for stubborn leftovers.
pub(crate) async fn remove_s3_recursive(
    client: &Client,
    bucket: &str,
    path: &RemotePath,
    keys: Vec<String>,
) -> CoreResult<()> {
    let marker = path_to_prefix(path);
    let ordered = prepare_delete_keys(keys, &marker);
    if ordered.is_empty() {
        return Ok(());
    }

    for chunk in ordered.chunks(1000) {
        if chunk.len() == 1 {
            delete_single_object(client, bucket, &chunk[0]).await?;
            continue;
        }
        let objects: Vec<ObjectIdentifier> = chunk
            .iter()
            .filter_map(|k| ObjectIdentifier::builder().key(k).build().ok())
            .collect();
        if objects.is_empty() {
            continue;
        }
        let del = Delete::builder()
            .set_objects(Some(objects))
            .quiet(true)
            .build()
            .map_err(|e| CoreError::Connection {
                message: e.to_string(),
            })?;
        match client
            .delete_objects()
            .bucket(bucket)
            .delete(del)
            .send()
            .await
        {
            Ok(resp) => {
                if let Some(first) = resp.errors().first() {
                    let msg = format_delete_error_msg(
                        first.key().unwrap_or(path.as_str()),
                        first.code(),
                        first.message(),
                    );
                    return Err(map_delete_error_code(
                        first.key().unwrap_or(path.as_str()),
                        first.code(),
                        msg,
                    ));
                }
            }
            Err(err) if should_fallback_single_delete(&err) => {
                for key in chunk {
                    delete_single_object(client, bucket, key).await?;
                }
            }
            Err(err) => return Err(map_s3_err(path.as_str(), err)),
        }
    }

    if !marker.is_empty() {
        cleanup_remaining_keys(client, bucket, path, &marker).await?;
    }
    Ok(())
}

async fn cleanup_remaining_keys(
    client: &Client,
    bucket: &str,
    path: &RemotePath,
    marker: &str,
) -> CoreResult<()> {
    let out = client
        .list_objects_v2()
        .bucket(bucket)
        .prefix(marker)
        .send()
        .await
        .map_err(|e| map_s3_err(path.as_str(), e))?;
    let mut leftovers: Vec<String> = out
        .contents()
        .iter()
        .filter_map(|o| o.key().map(str::to_string))
        .collect();
    if leftovers.is_empty() {
        return Ok(());
    }
    leftovers = prepare_delete_keys(leftovers, "");
    for key in &leftovers {
        delete_single_object(client, bucket, key).await?;
    }
    let check = client
        .list_objects_v2()
        .bucket(bucket)
        .prefix(marker)
        .max_keys(1)
        .send()
        .await
        .map_err(|e| map_s3_err(path.as_str(), e))?;
    if let Some(stuck) = check.contents().first().and_then(|o| o.key()) {
        return Err(CoreError::Connection {
            message: format!("Folder {path} still contains undeleted object: {stuck}"),
        });
    }
    Ok(())
}

async fn delete_single_object(client: &Client, bucket: &str, key: &str) -> CoreResult<()> {
    client
        .delete_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .map_err(|e| map_s3_err(key, e))?;
    Ok(())
}

fn should_fallback_single_delete<E, R>(err: &aws_sdk_s3::error::SdkError<E, R>) -> bool
where
    E: ProvideErrorMetadata,
{
    matches!(
        err.as_service_error().and_then(ProvideErrorMetadata::code),
        Some(
            "MissingContentMD5"
                | "InvalidContentMD5"
                | "NotImplemented"
                | "XAmzContentSHA256Mismatch"
                | "BadRequest"
                | "InvalidRequest"
        )
    )
}

fn format_delete_error_msg(key: &str, code: Option<&str>, message: Option<&str>) -> String {
    match (code, message) {
        (Some(c), Some(m)) if !m.trim().is_empty() => format!("Failed to delete {key}: {c}: {m}"),
        (Some(c), _) => format!("Failed to delete {key}: {c}"),
        (None, Some(m)) if !m.trim().is_empty() => format!("Failed to delete {key}: {m}"),
        _ => format!("Failed to delete {key}"),
    }
}

fn map_delete_error_code(target: &str, code: Option<&str>, msg: String) -> CoreError {
    match code {
        Some("AccessDenied") => CoreError::AuthFailed {
            target: target.to_string(),
            reason: msg,
        },
        _ => CoreError::Connection { message: msg },
    }
}

/// Fast single-pass S3/MinIO directory search using `list_objects_v2` without delimiter.
pub(crate) async fn search_s3_dirs(
    client: &Client,
    bucket: &str,
    base: &RemotePath,
    query: &str,
    limit: usize,
) -> CoreResult<Vec<RemotePath>> {
    let prefix = path_to_prefix(base);
    let mut keys = Vec::new();
    let mut token: Option<String> = None;

    while keys.len() < MAX_SEARCH_SCANNED_KEYS {
        let mut req = client.list_objects_v2().bucket(bucket).prefix(&prefix);
        if let Some(tok) = token.take() {
            req = req.continuation_token(tok);
        }
        let out = req.send().await.map_err(|e| map_s3_err(base.as_str(), e))?;
        for obj in out.contents() {
            if let Some(k) = obj.key() {
                keys.push(k.to_string());
                if keys.len() >= MAX_SEARCH_SCANNED_KEYS {
                    break;
                }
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

    Ok(extract_matching_dirs(&keys, base, query, limit.max(1)))
}

fn extract_matching_dirs(
    keys: &[String],
    base: &RemotePath,
    query: &str,
    limit: usize,
) -> Vec<RemotePath> {
    let needle = query.trim().to_ascii_lowercase();
    let base_str = base.as_str();
    let mut dirs = BTreeSet::new();

    for key in keys {
        let Some(slash_idx) = key.rfind('/') else {
            continue;
        };
        let mut dir_slice = &key[..=slash_idx];
        while let Some(pos) = dir_slice.strip_suffix('/').and_then(|s| s.rfind('/')) {
            insert_dir_if_match(&mut dirs, &dir_slice[..dir_slice.len()], base_str, &needle);
            dir_slice = &dir_slice[..=pos];
        }
        if !dir_slice.is_empty() {
            insert_dir_if_match(&mut dirs, dir_slice, base_str, &needle);
        }
    }

    dirs.into_iter()
        .take(limit)
        .filter_map(|p| RemotePath::parse(&p).ok())
        .collect()
}

fn insert_dir_if_match(
    dirs: &mut BTreeSet<String>,
    raw_prefix: &str,
    base_str: &str,
    needle: &str,
) {
    let Some(rp) = key_to_path(raw_prefix) else {
        return;
    };
    let s = rp.as_str();
    if s == "/" || s == base_str {
        return;
    }
    if needle.is_empty() || s.to_ascii_lowercase().contains(needle) {
        dirs.insert(s.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_unique_nested_dirs_and_filters_case_insensitive() {
        let keys = vec![
            "media/ads/2026/banner.gif".to_string(),
            "media/ads/2026/logo.png".to_string(),
            "media/videos/intro.mp4".to_string(),
            "archive/2025/".to_string(),
            "README.md".to_string(),
        ];
        let root = RemotePath::root();
        let all = extract_matching_dirs(&keys, &root, "", 50);
        let all_strs: Vec<&str> = all.iter().map(RemotePath::as_str).collect();
        assert_eq!(
            all_strs,
            vec![
                "/archive",
                "/archive/2025",
                "/media",
                "/media/ads",
                "/media/ads/2026",
                "/media/videos",
            ]
        );

        let ads = extract_matching_dirs(&keys, &root, "ADS", 10);
        let ads_strs: Vec<&str> = ads.iter().map(RemotePath::as_str).collect();
        assert_eq!(ads_strs, vec!["/media/ads", "/media/ads/2026"]);

        let limited = extract_matching_dirs(&keys, &root, "", 2);
        assert_eq!(limited.len(), 2);
    }

    #[test]
    fn formats_and_maps_partial_delete_errors() {
        let msg = format_delete_error_msg("media/ads/a.txt", Some("AccessDenied"), Some("denied"));
        assert!(msg.contains("media/ads/a.txt"));
        assert!(msg.contains("AccessDenied"));
        let err = map_delete_error_code("media/ads/a.txt", Some("AccessDenied"), msg);
        assert!(matches!(err, CoreError::AuthFailed { .. }));
    }

    #[test]
    fn clamps_presign_ttl_to_sigv4_bounds() {
        assert_eq!(clamp_presign_ttl(5), Duration::from_secs(60));
        assert_eq!(clamp_presign_ttl(3600), Duration::from_secs(3600));
        assert_eq!(clamp_presign_ttl(9_999_999), Duration::from_secs(604_800));
    }

    #[test]
    fn prepare_delete_keys_orders_deepest_files_before_markers_and_dedups() {
        let keys = vec![
            "media/ads/".to_string(),
            "media/ads/a.txt".to_string(),
            "media/ads/sub/".to_string(),
            "media/ads/sub/b.txt".to_string(),
            "media/ads/a.txt".to_string(),
        ];
        let ordered = prepare_delete_keys(keys, "media/ads/");
        assert_eq!(
            ordered,
            vec![
                "media/ads/sub/b.txt",
                "media/ads/a.txt",
                "media/ads/sub/",
                "media/ads/",
            ]
        );
        // Missing marker is appended last.
        let without_marker = prepare_delete_keys(vec!["dir/file.bin".to_string()], "dir/");
        assert_eq!(without_marker, vec!["dir/file.bin", "dir/"]);
    }
}
