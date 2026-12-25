//! OS- and architecture-aware release installer selection for the auto-updater.

use super::{GhAsset, UpdateAsset};

/// Select the best matching installer asset for the current OS and CPU architecture.
pub(crate) fn select_platform_asset(assets: &[GhAsset]) -> Option<UpdateAsset> {
    select_for_target(assets, std::env::consts::OS, std::env::consts::ARCH)
}

pub(crate) fn select_for_target(assets: &[GhAsset], os: &str, arch: &str) -> Option<UpdateAsset> {
    let arch_tokens = arch_aliases(arch);
    let found = match os {
        "macos" => find_preferred(assets, &[".dmg"], Some(&arch_tokens), None),
        "windows" => find_preferred(
            assets,
            &["-setup.exe", ".msi", ".zip"],
            Some(&arch_tokens),
            Some("win"),
        ),
        "linux" => find_preferred(
            assets,
            &[".appimage", ".deb", ".rpm", ".tar.gz"],
            Some(&arch_tokens),
            None,
        ),
        _ => None,
    }?;

    Some(UpdateAsset {
        name: found.name.clone(),
        download_url: found.browser_download_url.clone(),
        size: found.size,
    })
}

fn arch_aliases(arch: &str) -> Vec<&'static str> {
    match arch {
        "aarch64" | "arm64" => vec!["arm64", "aarch64"],
        "x86_64" | "amd64" => vec!["x86_64", "amd64", "x64"],
        _ => Vec::new(),
    }
}

fn find_preferred<'a>(
    assets: &'a [GhAsset],
    suffixes: &[&str],
    arch_tokens: Option<&[&str]>,
    required_substring: Option<&str>,
) -> Option<&'a GhAsset> {
    let matches_base = |name: &str, suffix: &str| {
        name.ends_with(suffix) && required_substring.is_none_or(|sub| name.contains(sub))
    };

    for suffix in suffixes {
        if let Some(tokens) = arch_tokens.filter(|t| !t.is_empty()) {
            if let Some(hit) = assets.iter().find(|a| {
                let low = a.name.to_ascii_lowercase();
                matches_base(&low, suffix) && tokens.iter().any(|tok| low.contains(tok))
            }) {
                return Some(hit);
            }
        }
    }

    for suffix in suffixes {
        if let Some(hit) = assets.iter().find(|a| {
            let low = a.name.to_ascii_lowercase();
            matches_base(&low, suffix)
        }) {
            return Some(hit);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.com/{name}"),
            size: 100,
        }
    }

    #[test]
    fn selects_arch_matched_macos_dmg() {
        let list = vec![
            asset("gravbay-0.2.0-macos-x86_64.dmg"),
            asset("gravbay-0.2.0-macos-arm64.dmg"),
        ];
        assert_eq!(
            select_for_target(&list, "macos", "aarch64").map(|a| a.name),
            Some("gravbay-0.2.0-macos-arm64.dmg".to_string())
        );
        assert_eq!(
            select_for_target(&list, "macos", "x86_64").map(|a| a.name),
            Some("gravbay-0.2.0-macos-x86_64.dmg".to_string())
        );
    }

    #[test]
    fn prefers_windows_setup_over_msi_and_zip() {
        let list = vec![
            asset("gravbay-0.2.0-windows-x86_64.zip"),
            asset("gravbay-0.2.0-windows-arm64-setup.exe"),
            asset("gravbay-0.2.0-windows-x86_64.msi"),
            asset("gravbay-0.2.0-windows-x86_64-setup.exe"),
        ];
        assert_eq!(
            select_for_target(&list, "windows", "x86_64").map(|a| a.name),
            Some("gravbay-0.2.0-windows-x86_64-setup.exe".to_string())
        );
        assert_eq!(
            select_for_target(&list, "windows", "aarch64").map(|a| a.name),
            Some("gravbay-0.2.0-windows-arm64-setup.exe".to_string())
        );
    }

    #[test]
    fn prefers_linux_appimage_then_deb_matching_arch() {
        let list = vec![
            asset("gravbay_0.2.0-1_amd64.deb"),
            asset("gravbay-0.2.0-linux-x86_64.AppImage"),
        ];
        assert_eq!(
            select_for_target(&list, "linux", "x86_64").map(|a| a.name),
            Some("gravbay-0.2.0-linux-x86_64.AppImage".to_string())
        );
        let deb_only = vec![
            asset("gravbay_0.2.0-1_arm64.deb"),
            asset("gravbay_0.2.0-1_amd64.deb"),
        ];
        assert_eq!(
            select_for_target(&deb_only, "linux", "x86_64").map(|a| a.name),
            Some("gravbay_0.2.0-1_amd64.deb".to_string())
        );
    }
}
