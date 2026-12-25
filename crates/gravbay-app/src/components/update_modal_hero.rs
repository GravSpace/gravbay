//! Version-delta hero card and package trust chips for the auto-update dialog.

use gpui_kit::assets::IconName;
use gpui_kit::{div, px, rgba, FontWeight, IntoElement, ParentElement, Rgba, Styled};
use gravbay_core::entry::format_bytes;

use crate::icons::icon;
use crate::theme::Palette;
use crate::updater::{semver, UpdateInfo, CURRENT_VERSION};

/// Render the M3 tonal hero card highlighting the version jump and package metadata.
pub(crate) fn render_version_hero(p: Palette, info: &UpdateInfo) -> impl IntoElement {
    let channel_badge = prerelease_label(&info.version).map(|label| {
        div()
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(999.0))
            .bg(p.bg_surface)
            .border_1()
            .border_color(p.border_pill_active)
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.on_primary_container)
            .child(label)
    });

    let top_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_primary_container)
                        .opacity(0.75)
                        .child(format!("v{CURRENT_VERSION}")),
                )
                .child(icon(IconName::ArrowRight, 13.0, p.on_primary_container))
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(3.0))
                        .rounded(px(999.0))
                        .bg(p.primary)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.on_primary)
                        .child(format!("v{}", info.version)),
                ),
        )
        .children(channel_badge);

    let asset_label = info
        .asset
        .as_ref()
        .map(|a| format!("{} · {}", installer_summary(&a.name), format_bytes(a.size)))
        .unwrap_or_else(|| "Release page download".to_string());

    let meta_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon(IconName::FileArchive, 13.0, p.on_primary_container))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.on_primary_container)
                        .truncate()
                        .child(asset_label),
                ),
        )
        .child(trust_chip(
            p,
            info.asset.is_some(),
            info.checksum_url.is_some(),
        ));

    div()
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .rounded(px(16.0))
        .bg(p.primary_container)
        .border_1()
        .border_color(p.border_pill_active)
        .child(top_row)
        .child(meta_row)
}

fn trust_chip(p: Palette, has_asset: bool, has_checksum: bool) -> impl IntoElement {
    let (glyph, label, fg, bg) = if !has_asset {
        (
            IconName::ExternalLink,
            "Web",
            p.on_primary_container,
            p.bg_surface,
        )
    } else if has_checksum {
        (
            IconName::Shield,
            "SHA-256",
            p.status_success,
            success_tint(p),
        )
    } else {
        (
            IconName::ShieldAlert,
            "No checksum",
            p.status_warning,
            warning_tint(p),
        )
    };
    div()
        .flex_shrink_0()
        .px(px(8.0))
        .py(px(2.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(icon(glyph, 11.5, fg))
        .child(label)
}

/// Map a release asset filename to a compact human-readable installer label.
pub(crate) fn installer_summary(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.ends_with(".dmg") {
        "DMG · macOS"
    } else if low.ends_with("-setup.exe") {
        "Setup · Windows"
    } else if low.ends_with(".msi") {
        "MSI · Windows"
    } else if low.ends_with(".zip") {
        "ZIP archive"
    } else if low.ends_with(".appimage") {
        "AppImage · Linux"
    } else if low.ends_with(".deb") {
        "DEB · Linux"
    } else if low.ends_with(".rpm") {
        "RPM · Linux"
    } else if low.ends_with(".tar.gz") {
        "tar.gz archive"
    } else {
        "Installer package"
    }
}

fn prerelease_label(version: &str) -> Option<&'static str> {
    if !semver::is_prerelease(version) {
        return None;
    }
    let low = version.to_ascii_lowercase();
    if low.contains("alpha") {
        Some("Alpha")
    } else if low.contains("beta") {
        Some("Beta")
    } else if low.contains("rc") {
        Some("RC")
    } else {
        Some("Prerelease")
    }
}

/// Soft tonal tint for verified/success badges harmonized with light & dark mode.
pub(crate) fn success_tint(p: Palette) -> Rgba {
    if p.is_dark {
        rgba(0x7DDCA51F)
    } else {
        rgba(0x16794B18)
    }
}

/// Soft tonal tint for unverified/warning badges harmonized with light & dark mode.
pub(crate) fn warning_tint(p: Palette) -> Rgba {
    if p.is_dark {
        rgba(0xF2C96B1A)
    } else {
        rgba(0xA66D0014)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_installer_and_channel_labels() {
        assert_eq!(
            installer_summary("gravbay-0.2.0-macos-arm64.dmg"),
            "DMG · macOS"
        );
        assert_eq!(
            installer_summary("gravbay-0.2.0-windows-x86_64-setup.exe"),
            "Setup · Windows"
        );
        assert_eq!(
            installer_summary("gravbay-0.2.0-linux-x86_64.AppImage"),
            "AppImage · Linux"
        );
        assert_eq!(prerelease_label("0.2.0-beta.1"), Some("Beta"));
        assert_eq!(prerelease_label("0.2.0"), None);
    }
}
