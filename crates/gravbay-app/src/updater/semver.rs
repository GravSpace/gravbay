//! Minimal SemVer 2.0.0 comparator for release checks (zero extra crates).

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Alpha(String),
}

/// Return `true` when `candidate` represents a strictly newer version than `current`.
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let (Some(cur), Some(cand)) = (parse_version(current), parse_version(candidate)) else {
        return false;
    };
    compare_versions(&cand, &cur) == Ordering::Greater
}

/// Return `true` when `version` contains a prerelease suffix (e.g. `0.1.0-beta.1`).
pub fn is_prerelease(version: &str) -> bool {
    parse_version(version).is_some_and(|v| !v.pre.is_empty())
}

/// Strip a leading `v`/`V` prefix from a release tag name.
pub fn normalize_tag(tag: &str) -> &str {
    let trimmed = tag.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let cleaned = normalize_tag(raw);
    let no_build = cleaned.split('+').next()?;
    let (core, pre_str) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let pre = pre_str
        .map(|s| {
            s.split('.')
                .filter(|seg| !seg.is_empty())
                .map(|seg| match seg.parse::<u64>() {
                    Ok(n) => PreId::Num(n),
                    Err(_) => PreId::Alpha(seg.to_ascii_lowercase()),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(ParsedVersion {
        major,
        minor,
        patch,
        pre,
    })
}

fn compare_versions(a: &ParsedVersion, b: &ParsedVersion) -> Ordering {
    (a.major, a.minor, a.patch)
        .cmp(&(b.major, b.minor, b.patch))
        .then_with(|| compare_pre(&a.pre, &b.pre))
}

fn compare_pre(a: &[PreId], b: &[PreId]) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (x, y) in a.iter().zip(b.iter()) {
                let ord = match (x, y) {
                    (PreId::Num(nx), PreId::Num(ny)) => nx.cmp(ny),
                    (PreId::Num(_), PreId::Alpha(_)) => Ordering::Less,
                    (PreId::Alpha(_), PreId::Num(_)) => Ordering::Greater,
                    (PreId::Alpha(sx), PreId::Alpha(sy)) => sx.cmp(sy),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            a.len().cmp(&b.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_beta_and_stable_versions() {
        assert!(is_newer("0.1.0-beta.1", "v0.1.0-beta.2"));
        assert!(is_newer("0.1.0-beta.2", "v0.1.0-rc.1"));
        assert!(is_newer("0.1.0-rc.1", "v0.1.0"));
        assert!(is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("0.1.0-beta.2", "v0.1.0-beta.1"));
        assert!(!is_newer("0.1.0", "v0.1.0-beta.9"));
        assert!(!is_newer("0.1.0", "v0.1.0"));
        assert!(is_prerelease("0.1.0-beta.1"));
        assert!(!is_prerelease("0.1.0"));
    }
}
