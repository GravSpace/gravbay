//! Pure conversions between [`RemotePath`] and S3 object keys / prefixes.

use gravbay_core::RemotePath;

/// Convert a [`RemotePath`] into an S3 object key (no leading slash).
pub fn path_to_key(path: &RemotePath) -> String {
    path.as_str().trim_start_matches('/').to_string()
}

/// Convert a [`RemotePath`] into an S3 directory prefix ending in `/` (or `""` for root).
pub fn path_to_prefix(path: &RemotePath) -> String {
    let key = path_to_key(path);
    if key.is_empty() {
        String::new()
    } else if key.ends_with('/') {
        key
    } else {
        format!("{key}/")
    }
}

/// Convert an S3 object key or prefix back into a normalized [`RemotePath`].
pub fn key_to_path(key: &str) -> Option<RemotePath> {
    let trimmed = key.trim_matches('/');
    if trimmed.is_empty() {
        Some(RemotePath::root())
    } else {
        RemotePath::parse(&format!("/{trimmed}")).ok()
    }
}

/// Build an RFC 3986 percent-encoded `CopySource` header value (`bucket/key`).
pub fn copy_source(bucket: &str, key: &str) -> String {
    let mut out = String::with_capacity(bucket.len() + key.len() + 8);
    out.push_str(bucket);
    for seg in key.split('/').filter(|s| !s.is_empty()) {
        out.push('/');
        for byte in seg.bytes() {
            let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
            if safe {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_paths_and_prefixes() {
        let root = RemotePath::root();
        assert_eq!(path_to_key(&root), "");
        assert_eq!(path_to_prefix(&root), "");

        let file = RemotePath::parse("/assets/logo.png").expect("valid");
        assert_eq!(path_to_key(&file), "assets/logo.png");
        assert_eq!(path_to_prefix(&file), "assets/logo.png/");

        assert_eq!(
            key_to_path("assets/").map(|p| p.as_str().to_string()),
            Some("/assets".to_string())
        );
        assert_eq!(
            key_to_path("").map(|p| p.as_str().to_string()),
            Some("/".to_string())
        );
        assert_eq!(
            copy_source("my-bucket", "dir/my file.txt"),
            "my-bucket/dir/my%20file.txt"
        );
    }
}
