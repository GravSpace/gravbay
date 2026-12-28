//! Grouped protocol selector and one-click S3/WebDAV provider preset chips.

use std::rc::Rc;

use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled,
};
use gravbay_core::ProtocolKind;

use crate::components::modal_ui::{label_text, segmented_item, segmented_track};
use crate::components::ArgCallback;
use crate::theme::Palette;

/// One-click endpoint/path presets for S3-compatible and WebDAV providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPreset {
    AwsS3,
    CloudflareR2,
    Minio,
    Wasabi,
    BackblazeB2,
    DigitalOceanSpaces,
    Hetzner,
    Scaleway,
    Linode,
    Contabo,
    SupabaseS3,
    Nextcloud,
    OwnCloud,
    Koofr,
    PCloud,
    BoxDav,
    Fastmail,
    YandexDisk,
    SynologyNas,
    WebDavCustom,
}

impl ProviderPreset {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AwsS3 => "AWS",
            Self::CloudflareR2 => "R2",
            Self::Minio => "MinIO",
            Self::Wasabi => "Wasabi",
            Self::BackblazeB2 => "B2",
            Self::DigitalOceanSpaces => "DO Spaces",
            Self::Hetzner => "Hetzner",
            Self::Scaleway => "Scaleway",
            Self::Linode => "Linode",
            Self::Contabo => "Contabo",
            Self::SupabaseS3 => "Supabase",
            Self::Nextcloud => "Nextcloud",
            Self::OwnCloud => "OwnCloud",
            Self::Koofr => "Koofr",
            Self::PCloud => "pCloud",
            Self::BoxDav => "Box",
            Self::Fastmail => "Fastmail",
            Self::YandexDisk => "Yandex",
            Self::SynologyNas => "NAS",
            Self::WebDavCustom => "Custom",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::AwsS3 => "preset-aws",
            Self::CloudflareR2 => "preset-r2",
            Self::Minio => "preset-minio",
            Self::Wasabi => "preset-wasabi",
            Self::BackblazeB2 => "preset-b2",
            Self::DigitalOceanSpaces => "preset-do",
            Self::Hetzner => "preset-hetzner",
            Self::Scaleway => "preset-scaleway",
            Self::Linode => "preset-linode",
            Self::Contabo => "preset-contabo",
            Self::SupabaseS3 => "preset-supabase",
            Self::Nextcloud => "preset-nextcloud",
            Self::OwnCloud => "preset-owncloud",
            Self::Koofr => "preset-koofr",
            Self::PCloud => "preset-pcloud",
            Self::BoxDav => "preset-box",
            Self::Fastmail => "preset-fastmail",
            Self::YandexDisk => "preset-yandex",
            Self::SynologyNas => "preset-nas",
            Self::WebDavCustom => "preset-webdav-custom",
        }
    }

    /// Default `(endpoint, region, force_path_style, base_path, use_tls, port)` values.
    pub const fn defaults(
        self,
    ) -> (&'static str, &'static str, bool, &'static str, bool, &'static str) {
        match self {
            Self::AwsS3 => ("", "us-east-1", false, "", true, "443"),
            Self::CloudflareR2 => (
                "https://<account-id>.r2.cloudflarestorage.com",
                "auto",
                false,
                "",
                true,
                "443",
            ),
            Self::Minio => ("http://127.0.0.1:9000", "us-east-1", true, "", false, "9000"),
            Self::Wasabi => ("https://s3.wasabisys.com", "us-east-1", false, "", true, "443"),
            Self::BackblazeB2 => (
                "https://s3.us-west-004.backblazeb2.com",
                "us-west-004",
                false,
                "",
                true,
                "443",
            ),
            Self::DigitalOceanSpaces => (
                "https://sgp1.digitaloceanspaces.com",
                "sgp1",
                false,
                "",
                true,
                "443",
            ),
            Self::Hetzner => (
                "https://fsn1.your-objectstorage.com",
                "fsn1",
                false,
                "",
                true,
                "443",
            ),
            Self::Scaleway => (
                "https://s3.fr-par.scw.cloud",
                "fr-par",
                false,
                "",
                true,
                "443",
            ),
            Self::Linode => (
                "https://us-east-1.linodeobjects.com",
                "us-east-1",
                false,
                "",
                true,
                "443",
            ),
            Self::Contabo => (
                "https://eu2.contabostorage.com",
                "default",
                true,
                "",
                true,
                "443",
            ),
            Self::SupabaseS3 => (
                "https://<project-ref>.supabase.co/storage/v1/s3",
                "us-east-1",
                true,
                "",
                true,
                "443",
            ),
            Self::Nextcloud => ("", "", false, "/remote.php/dav/files/<user>/", true, "443"),
            Self::OwnCloud => ("", "", false, "/remote.php/webdav/", true, "443"),
            Self::Koofr => ("app.koofr.net", "", false, "/dav/Koofr/", true, "443"),
            Self::PCloud => ("webdav.pcloud.com", "", false, "/", true, "443"),
            Self::BoxDav => ("dav.box.com", "", false, "/dav/", true, "443"),
            Self::Fastmail => ("myfiles.fastmail.com", "", false, "/", true, "443"),
            Self::YandexDisk => ("webdav.yandex.com", "", false, "/", true, "443"),
            Self::SynologyNas => ("", "", false, "/", true, "5006"),
            Self::WebDavCustom => ("", "", false, "/dav", true, "443"),
        }
    }
}

const SERVER_PROTOCOLS: [ProtocolKind; 5] = [
    ProtocolKind::Sftp,
    ProtocolKind::Ftp,
    ProtocolKind::Ftps,
    ProtocolKind::WebDav,
    ProtocolKind::S3,
];

const OTHER_PROTOCOLS: [ProtocolKind; 3] = [
    ProtocolKind::Telegram,
    ProtocolKind::GoogleDrive,
    ProtocolKind::Local,
];

const S3_PRESETS: [ProviderPreset; 11] = [
    ProviderPreset::AwsS3,
    ProviderPreset::CloudflareR2,
    ProviderPreset::Minio,
    ProviderPreset::Wasabi,
    ProviderPreset::BackblazeB2,
    ProviderPreset::DigitalOceanSpaces,
    ProviderPreset::Hetzner,
    ProviderPreset::Scaleway,
    ProviderPreset::Linode,
    ProviderPreset::Contabo,
    ProviderPreset::SupabaseS3,
];

const WEBDAV_PRESETS: [ProviderPreset; 9] = [
    ProviderPreset::Nextcloud,
    ProviderPreset::OwnCloud,
    ProviderPreset::Koofr,
    ProviderPreset::PCloud,
    ProviderPreset::BoxDav,
    ProviderPreset::Fastmail,
    ProviderPreset::YandexDisk,
    ProviderPreset::SynologyNas,
    ProviderPreset::WebDavCustom,
];

fn proto_btn_id(kind: ProtocolKind) -> &'static str {
    match kind {
        ProtocolKind::Sftp => "proto-sftp",
        ProtocolKind::Ftp => "proto-ftp",
        ProtocolKind::Ftps => "proto-ftps",
        ProtocolKind::WebDav => "proto-webdav",
        ProtocolKind::S3 => "proto-s3",
        ProtocolKind::Telegram => "proto-telegram",
        ProtocolKind::GoogleDrive => "proto-gdrive",
        ProtocolKind::Local => "proto-local",
    }
}

fn proto_label(kind: ProtocolKind) -> &'static str {
    match kind {
        ProtocolKind::GoogleDrive => "Google Drive",
        ProtocolKind::Local => "Local Folder",
        other => other.display_name(),
    }
}

/// Render the two-row grouped protocol selector (`Servers` + `Cloud & Local`).
pub fn render_protocol_selector(
    p: Palette,
    active: ProtocolKind,
    on_protocol: ArgCallback<ProtocolKind>,
) -> impl IntoElement {
    let cb = Rc::new(on_protocol);
    let mut row1 = div().w_full().flex().items_center().gap(px(2.0));
    for kind in SERVER_PROTOCOLS {
        let cb_c = cb.clone();
        row1 = row1.child(segmented_item(
            p,
            proto_btn_id(kind),
            proto_label(kind),
            active == kind,
            move |w, cx| cb_c(kind, w, cx),
        ));
    }
    let mut row2 = div().w_full().flex().items_center().gap(px(2.0));
    for kind in OTHER_PROTOCOLS {
        let cb_c = cb.clone();
        row2 = row2.child(segmented_item(
            p,
            proto_btn_id(kind),
            proto_label(kind),
            active == kind,
            move |w, cx| cb_c(kind, w, cx),
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(label_text(p, "Protocol"))
        .child(segmented_track(p, row1))
        .child(segmented_track(p, row2))
}

/// Render quiet one-click preset chips for S3-compatible or WebDAV providers.
pub fn render_provider_presets(
    p: Palette,
    protocol: ProtocolKind,
    on_preset: ArgCallback<ProviderPreset>,
) -> impl IntoElement {
    let presets: &[ProviderPreset] = match protocol {
        ProtocolKind::S3 => &S3_PRESETS,
        ProtocolKind::WebDav => &WEBDAV_PRESETS,
        _ => &[],
    };
    let cb = Rc::new(on_preset);
    let mut chips = div().flex().flex_wrap().items_center().gap(px(6.0));
    for preset in presets {
        let pr = *preset;
        let cb_c = cb.clone();
        chips = chips.child(
            div()
                .id(pr.id())
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(999.0))
                .bg(p.bg_pill_idle)
                .border_1()
                .border_color(p.border_subtle)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_secondary)
                .cursor_pointer()
                .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                .on_click(move |_, w, cx| cb_c(pr, w, cx))
                .child(pr.label()),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(label_text(p, "Quick presets"))
        .child(chips)
}
