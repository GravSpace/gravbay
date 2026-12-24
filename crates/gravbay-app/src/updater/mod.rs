//! Zero-telemetry GitHub Releases update checker, downloader, and SHA-256 verifier.

pub mod semver;

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use gravbay_core::{CoreError, CoreResult};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// Default GitHub repository slug matching `Cargo.toml`.
pub const DEFAULT_REPO: &str = "GravSpace/gravbay";
/// Current compiled application version.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Metadata describing a newer available release.
#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub title: String,
    pub notes: String,
    pub html_url: String,
    pub asset: Option<UpdateAsset>,
    pub checksum_url: Option<String>,
}

/// Platform-matched downloadable installer asset.
#[derive(Debug, Clone)]
pub struct UpdateAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

/// Interactive state for the auto-update dialog.
#[derive(Debug, Clone)]
pub struct UpdateDraft {
    pub info: UpdateInfo,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub ready_path: Option<PathBuf>,
    pub verified_sha256: bool,
    pub error: Option<String>,
}

impl UpdateDraft {
    /// Wrap a discovered release into modal draft state.
    pub fn from_info(info: UpdateInfo) -> Self {
        let total_bytes = info.asset.as_ref().map_or(0, |a| a.size);
        Self {
            info,
            downloading: false,
            downloaded_bytes: 0,
            total_bytes,
            ready_path: None,
            verified_sha256: false,
            error: None,
        }
    }

    /// Return download fraction in `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.downloaded_bytes as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Check GitHub Releases for a newer version than `current_version`.
///
/// Includes prereleases when `current_version` itself is a prerelease (e.g. `0.1.0-beta.1`).
pub async fn check_for_update(current_version: &str, repo: &str) -> CoreResult<Option<UpdateInfo>> {
    let client = http_client(Duration::from_secs(12))?;
    let include_pre = semver::is_prerelease(current_version);
    let url = if include_pre {
        format!("https://api.github.com/repos/{repo}/releases?per_page=10")
    } else {
        format!("https://api.github.com/repos/{repo}/releases/latest")
    };
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Update check failed: {e}"),
        })?;
    if resp.status().as_u16() == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(CoreError::Connection {
            message: format!("Update server returned HTTP {}", resp.status().as_u16()),
        });
    }
    let body = resp.text().await.map_err(|e| CoreError::Connection {
        message: format!("Failed to read release feed: {e}"),
    })?;
    let releases: Vec<GhRelease> = if include_pre {
        serde_json::from_str(&body).map_err(|e| CoreError::Config {
            message: format!("Invalid release feed JSON: {e}"),
        })?
    } else {
        let single: GhRelease = serde_json::from_str(&body).map_err(|e| CoreError::Config {
            message: format!("Invalid release JSON: {e}"),
        })?;
        vec![single]
    };
    Ok(pick_newest_release(current_version, releases, include_pre))
}

/// Download the platform installer asset to a local folder and verify SHA-256 when published.
pub async fn download_update(
    info: &UpdateInfo,
    on_progress: impl Fn(u64, u64) + Send,
) -> CoreResult<(PathBuf, bool)> {
    let asset = info.asset.as_ref().ok_or_else(|| CoreError::NotFound {
        path: format!("installer for {} on {}", info.tag, std::env::consts::OS),
    })?;
    let target_dir = update_download_dir();
    tokio::fs::create_dir_all(&target_dir).await?;
    let final_path = target_dir.join(&asset.name);
    let part_path = target_dir.join(format!("{}.part", asset.name));

    let client = http_client(Duration::from_secs(300))?;
    let resp = client
        .get(&asset.download_url)
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Download failed: {e}"),
        })?;
    if !resp.status().is_success() {
        return Err(CoreError::Connection {
            message: format!("Download returned HTTP {}", resp.status().as_u16()),
        });
    }
    let total = resp.content_length().unwrap_or(asset.size);
    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| CoreError::Connection {
            message: format!("Download stream interrupted: {e}"),
        })?;
        file.write_all(&bytes).await?;
        hasher.update(&bytes);
        received = received.saturating_add(bytes.len() as u64);
        on_progress(received, total);
    }
    file.flush().await?;
    drop(file);

    let actual_hex = format!("{:x}", hasher.finalize());
    let verified = if let Some(sum_url) = info.checksum_url.as_deref() {
        let sums_text = client
            .get(sum_url)
            .send()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Checksum fetch failed: {e}"),
            })?
            .text()
            .await
            .map_err(|e| CoreError::Connection {
                message: format!("Checksum read failed: {e}"),
            })?;
        if let Some(expected) = find_expected_sha256(&sums_text, &asset.name) {
            if !expected.eq_ignore_ascii_case(&actual_hex) {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::Config {
                    message: "SHA-256 checksum mismatch; downloaded file removed".to_string(),
                });
            }
            true
        } else {
            false
        }
    } else {
        false
    };

    tokio::fs::rename(&part_path, &final_path).await?;
    Ok((final_path, verified))
}

/// Launch the downloaded installer (`.dmg`, `.AppImage`, `.zip`) or release page.
pub fn open_target(path: &Path) -> CoreResult<()> {
    open::that(path).map_err(|e| CoreError::Connection {
        message: format!("Failed to open {}: {e}", path.display()),
    })
}

fn http_client(timeout: Duration) -> CoreResult<Client> {
    Client::builder()
        .timeout(timeout)
        .user_agent(format!("gravbay/{CURRENT_VERSION}"))
        .build()
        .map_err(|e| CoreError::Connection {
            message: format!("HTTP client error: {e}"),
        })
}

fn pick_newest_release(
    current: &str,
    releases: Vec<GhRelease>,
    include_pre: bool,
) -> Option<UpdateInfo> {
    let mut best: Option<UpdateInfo> = None;
    for rel in releases {
        if rel.draft || (rel.prerelease && !include_pre) {
            continue;
        }
        let ver = semver::normalize_tag(&rel.tag_name).to_string();
        if !semver::is_newer(current, &ver) {
            continue;
        }
        if let Some(prev) = &best {
            if !semver::is_newer(&prev.version, &ver) {
                continue;
            }
        }
        let checksum_url = rel
            .assets
            .iter()
            .find(|a| {
                let low = a.name.to_ascii_lowercase();
                low == "sha256sums" || low.ends_with(".sha256") || low.ends_with(".sha256sum")
            })
            .map(|a| a.browser_download_url.clone());
        let asset = select_platform_asset(&rel.assets);
        best = Some(UpdateInfo {
            title: rel
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("Gravbay {ver}")),
            notes: rel.body.unwrap_or_default().trim().to_string(),
            tag: rel.tag_name,
            version: ver,
            html_url: rel.html_url,
            asset,
            checksum_url,
        });
    }
    best
}

fn select_platform_asset(assets: &[GhAsset]) -> Option<UpdateAsset> {
    let os = std::env::consts::OS;
    let found = match os {
        "macos" => assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".dmg")),
        "linux" => assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".appimage"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".tar.gz"))
            }),
        "windows" => assets.iter().find(|a| {
            let low = a.name.to_ascii_lowercase();
            low.ends_with(".zip") && low.contains("win")
        }),
        _ => None,
    }?;
    Some(UpdateAsset {
        name: found.name.clone(),
        download_url: found.browser_download_url.clone(),
        size: found.size,
    })
}

fn find_expected_sha256(content: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.to_ascii_lowercase();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(file) = parts.next() else { continue };
        let clean = file.trim_start_matches('*').to_ascii_lowercase();
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && clean == target {
            return Some(hash.to_string());
        }
    }
    None
}

fn update_download_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .map(|h| {
            let dl = h.join("Downloads");
            if dl.is_dir() {
                dl
            } else {
                std::env::temp_dir().join("gravbay-updates")
            }
        })
        .unwrap_or_else(|| std::env::temp_dir().join("gravbay-updates"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sha256sums_line() {
        let hash = "a".repeat(64);
        let text = format!("{hash}  gravbay-0.2.0-macos.dmg\n");
        assert_eq!(
            find_expected_sha256(&text, "gravbay-0.2.0-macos.dmg"),
            Some(hash)
        );
        assert_eq!(find_expected_sha256(&text, "other.zip"), None);
    }

    #[test]
    fn picks_newest_valid_release() {
        let sample = vec![
            GhRelease {
                tag_name: "v0.1.0-beta.2".to_string(),
                name: Some("Beta 2".to_string()),
                body: Some("Notes".to_string()),
                html_url: "https://example.com/2".to_string(),
                draft: false,
                prerelease: true,
                assets: vec![],
            },
            GhRelease {
                tag_name: "v0.9.0".to_string(),
                name: Some("Draft".to_string()),
                body: None,
                html_url: "https://example.com/draft".to_string(),
                draft: true,
                prerelease: false,
                assets: vec![],
            },
        ];
        let picked = pick_newest_release("0.1.0-beta.1", sample, true).expect("update");
        assert_eq!(picked.version, "0.1.0-beta.2");
    }
}
