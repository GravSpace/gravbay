//! Normalized POSIX-style remote path representation.

use std::fmt;

use crate::{CoreError, CoreResult};

/// A normalized, absolute remote path using `/` separators.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemotePath(String);

impl RemotePath {
    /// Root path (`/`).
    #[must_use]
    pub fn root() -> Self {
        Self("/".to_string())
    }

    /// Parse and normalize a remote path string.
    ///
    /// Rejects empty strings and NUL bytes. Resolves `.` and `..` segments
    /// and collapses duplicate slashes.
    pub fn parse(raw: &str) -> CoreResult<Self> {
        if raw.is_empty() {
            return Err(CoreError::InvalidPath {
                path: raw.to_string(),
                reason: "path cannot be empty".to_string(),
            });
        }
        if raw.contains('\0') {
            return Err(CoreError::InvalidPath {
                path: raw.to_string(),
                reason: "path cannot contain NUL bytes".to_string(),
            });
        }
        let replaced = raw.replace('\\', "/");
        let mut segments: Vec<&str> = Vec::new();
        for part in replaced.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    segments.pop();
                }
                other => segments.push(other),
            }
        }
        if segments.is_empty() {
            Ok(Self::root())
        } else {
            Ok(Self(format!("/{}", segments.join("/"))))
        }
    }

    /// Borrow the normalized path string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns `true` if this path is `/`.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0 == "/"
    }

    /// Join a relative segment onto this path.
    pub fn join(&self, segment: &str) -> CoreResult<Self> {
        if segment.contains('\0') || segment.is_empty() {
            return Err(CoreError::InvalidPath {
                path: segment.to_string(),
                reason: "segment cannot be empty or contain NUL bytes".to_string(),
            });
        }
        let trimmed = segment.trim_start_matches(['/', '\\']);
        if self.is_root() {
            Self::parse(&format!("/{trimmed}"))
        } else {
            Self::parse(&format!("{}/{trimmed}", self.0))
        }
    }

    /// Return the parent directory, or `None` if already at `/`.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some(("", _)) => Some(Self::root()),
            Some((prefix, _)) => Some(Self(prefix.to_string())),
            None => Some(Self::root()),
        }
    }

    /// Return the final path component (`"/"` for root).
    #[must_use]
    pub fn file_name(&self) -> &str {
        if self.is_root() {
            return "/";
        }
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// Return clickable breadcrumb segments `(label, full_path)`.
    #[must_use]
    pub fn breadcrumbs(&self) -> Vec<(String, Self)> {
        let mut crumbs = vec![("/".to_string(), Self::root())];
        let mut current = String::new();
        for seg in self.0.split('/').filter(|s| !s.is_empty()) {
            current.push('/');
            current.push_str(seg);
            crumbs.push((seg.to_string(), Self(current.clone())));
        }
        crumbs
    }

    /// Returns `true` if the final segment begins with `.` (dotfiles).
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        !self.is_root() && self.file_name().starts_with('.')
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::RemotePath;

    #[test]
    fn normalizes_slashes_and_dot_segments() {
        let p = RemotePath::parse("var//www/./app/../html/").expect("valid path");
        assert_eq!(p.as_str(), "/var/www/html");
    }

    #[test]
    fn normalizes_windows_backslashes_and_root_clamp() {
        let p = RemotePath::parse(r"\\srv\..\..\etc\nginx").expect("valid path");
        assert_eq!(p.as_str(), "/etc/nginx");
    }

    #[test]
    fn rejects_empty_and_nul_paths() {
        assert!(RemotePath::parse("").is_err());
        assert!(RemotePath::parse("/bad\0path").is_err());
    }

    #[test]
    fn builds_parent_join_and_breadcrumbs() {
        let p = RemotePath::root()
            .join("var")
            .expect("var")
            .join("www")
            .expect("www");
        assert_eq!(p.file_name(), "www");
        assert_eq!(p.parent().expect("parent").as_str(), "/var");
        assert_eq!(p.breadcrumbs().len(), 3);
        assert!(RemotePath::root().parent().is_none());
    }
}
