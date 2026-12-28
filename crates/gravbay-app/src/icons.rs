//! Bundled Lucide icon helper and minimal composed asset source for Gravbay.

use std::borrow::Cow;

use gpui_kit::assets::{icon_assets, Assets, IconName};
use gpui_kit::{px, svg, AssetSource, IntoElement, Result, Rgba, SharedString, Styled};
use gravbay_core::{EntryKind, ProtocolKind, RemoteEntry};

/// Embedded full-color Concept B app mark (128×128 PNG) served via `GravbayAssets`.
pub const BRAND_LOGO_PATH: &str = "brand/gravbay-128.png";
const BRAND_LOGO_BYTES: &[u8] = include_bytes!("../../../assets/icons/png/gravbay-128.png");

/// Embedded Iconsax Linear `send-2` mark used for Telegram Drive.
pub const TELEGRAM_ICON_PATH: &str = "icons/telegram.svg";
const TELEGRAM_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/svg/telegram.svg");

/// Embedded Iconsax Linear `shield-user` mark (overrides missing Lucide `shield-user.svg`).
pub const SHIELD_USER_ICON_PATH: &str = "icons/shield-user.svg";
const SHIELD_USER_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/svg/shield-user.svg");

/// Embedded Iconsax Linear `user-add` mark (overrides missing Lucide `user-plus.svg`).
pub const USER_PLUS_ICON_PATH: &str = "icons/user-plus.svg";
const USER_PLUS_ICON_BYTES: &[u8] = include_bytes!("../../../assets/icons/svg/user-plus.svg");

const CUSTOM_SVGS: &[(&str, &[u8])] = &[
    (TELEGRAM_ICON_PATH, TELEGRAM_ICON_BYTES),
    (SHIELD_USER_ICON_PATH, SHIELD_USER_ICON_BYTES),
    (USER_PLUS_ICON_PATH, USER_PLUS_ICON_BYTES),
];

icon_assets!(
    ExtraIcons,
    [
        Activity,
        ArrowUpDown,
        Bookmark,
        CirclePlus,
        ClipboardPaste,
        Cloud,
        Database,
        Download,
        FileArchive,
        FileCode,
        FileImage,
        FileMusic,
        FilePlay,
        FileSpreadsheet,
        FolderInput,
        FolderPlus,
        FolderTree,
        House,
        Image,
        KeyRound,
        Link,
        Link2,
        List,
        Lock,
        Maximize2,
        Minimize2,
        Pencil,
        Rows2,
        Rows3,
        Save,
        Server,
        Shield,
        ShieldAlert,
        SlidersHorizontal,
        SquarePen,
        Trash,
        Upload,
        X,
    ]
);

/// Combines default `gpui-kit` component icons with Gravbay's extra Lucide glyphs and logo.
#[derive(Clone, Copy, Debug, Default)]
pub struct GravbayAssets;

impl AssetSource for GravbayAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == BRAND_LOGO_PATH {
            return Ok(Some(Cow::Borrowed(BRAND_LOGO_BYTES)));
        }
        if let Some((_, bytes)) = CUSTOM_SVGS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Ok(Some(bytes)) = ExtraIcons.load(path) {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = Assets.list(path)?;
        items.extend(ExtraIcons.list(path)?);
        if BRAND_LOGO_PATH.starts_with(path) {
            items.push(BRAND_LOGO_PATH.into());
        }
        for (svg_path, _) in CUSTOM_SVGS {
            if svg_path.starts_with(path) {
                items.push((*svg_path).into());
            }
        }
        Ok(items)
    }
}

/// Render a crisp monochrome Lucide SVG icon at an explicit pixel size and color.
pub fn icon(name: IconName, size: f32, color: Rgba) -> impl IntoElement {
    svg()
        .path(name.path())
        .flex_shrink_0()
        .size(px(size))
        .text_color(color)
}

/// Render a custom bundled SVG asset path at an explicit pixel size and color.
pub fn svg_icon(path: &'static str, size: f32, color: Rgba) -> impl IntoElement {
    svg()
        .path(path)
        .flex_shrink_0()
        .size(px(size))
        .text_color(color)
}

/// Return the SVG asset path for a remote protocol (custom Iconsax mark for Telegram).
pub fn protocol_icon_path(kind: ProtocolKind) -> SharedString {
    match kind {
        ProtocolKind::Telegram => SharedString::from(TELEGRAM_ICON_PATH),
        other => protocol_icon(other).path(),
    }
}

/// Render a protocol icon, using the bundled Iconsax mark for Telegram Drive.
pub fn protocol_glyph(kind: ProtocolKind, size: f32, color: Rgba) -> impl IntoElement {
    svg()
        .path(protocol_icon_path(kind))
        .flex_shrink_0()
        .size(px(size))
        .text_color(color)
}

/// Pick a fitting Lucide icon for a remote transfer protocol.
pub fn protocol_icon(kind: ProtocolKind) -> IconName {
    match kind {
        ProtocolKind::S3 => IconName::Cloud,
        ProtocolKind::WebDav => IconName::Globe,
        ProtocolKind::Ftps => IconName::Lock,
        ProtocolKind::Sftp => IconName::Server,
        ProtocolKind::Ftp => IconName::Database,
        ProtocolKind::Telegram => IconName::Send,
        ProtocolKind::GoogleDrive => IconName::Globe,
        ProtocolKind::Local => IconName::Folder,
    }
}

/// Pick a fitting Lucide icon and subtle accent color for a directory entry.
pub fn entry_icon(
    entry: &RemoteEntry,
    folder_color: Rgba,
    neutral: Rgba,
    accent: Rgba,
) -> (IconName, Rgba) {
    match entry.kind {
        EntryKind::Directory => return (IconName::Folder, folder_color),
        EntryKind::Symlink => return (IconName::Link2, accent),
        EntryKind::File => {}
    }
    let ext = entry
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    let (name, color) = match ext.as_deref() {
        Some(
            "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "html"
            | "css" | "scss" | "sql" | "sh" | "zsh" | "toml" | "yaml" | "yml" | "json" | "xml"
            | "ini" | "env",
        ) => (IconName::FileCode, neutral),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "psd" | "heic") => {
            (IconName::FileImage, neutral)
        }
        Some("zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "dmg") => {
            (IconName::FileArchive, neutral)
        }
        Some("csv" | "tsv" | "xls" | "xlsx" | "ods") => (IconName::FileSpreadsheet, neutral),
        Some("mp4" | "mov" | "mkv" | "webm" | "avi") => (IconName::FilePlay, neutral),
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac") => (IconName::FileMusic, neutral),
        Some("md" | "txt" | "pdf" | "doc" | "docx" | "rtf" | "log") => {
            (IconName::FileText, neutral)
        }
        _ => (IconName::File, neutral),
    };
    (name, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gravbay_assets_loads_brand_logo_and_extra_icons() {
        let logo = GravbayAssets
            .load(BRAND_LOGO_PATH)
            .ok()
            .flatten()
            .unwrap_or_default();
        assert!(logo.starts_with(&[0x89, b'P', b'N', b'G']));

        for path in [TELEGRAM_ICON_PATH, SHIELD_USER_ICON_PATH, USER_PLUS_ICON_PATH] {
            let bytes = GravbayAssets.load(path).ok().flatten().unwrap_or_default();
            assert!(
                std::str::from_utf8(&bytes)
                    .unwrap_or_default()
                    .contains("<svg"),
                "missing or invalid svg at {path}"
            );
        }

        for name in [
            IconName::Activity,
            IconName::ClipboardPaste,
            IconName::FolderInput,
            IconName::FolderTree,
            IconName::Image,
            IconName::Link,
            IconName::List,
        ] {
            let svg = GravbayAssets.load(&name.path());
            assert!(
                matches!(svg, Ok(Some(ref b)) if !b.is_empty()),
                "missing asset for {name:?} ({})",
                name.path()
            );
        }
    }
}
