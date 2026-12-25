//! Bookmark subtitle formatting, auto-grouping threshold, and context menu builder.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gravbay_core::{Bookmark, ProtocolKind};

use crate::components::chrome_ui::{m3_menu_item, styled_menu};
use crate::components::sidebar::SidebarCallbacks;
use crate::theme::Palette;

/// Format a concise secondary line for a bookmark row (e.g. `SFTP · root@10.0.0.1:7557`).
pub fn bookmark_subtitle(bm: &Bookmark) -> String {
    let proto = bm.protocol.display_name();
    match bm.protocol {
        ProtocolKind::S3 => {
            let bucket = bm.bucket.as_deref().unwrap_or(&bm.host);
            if let Some(region) = bm.region.as_deref().filter(|r| !r.is_empty()) {
                format!("{proto} · {bucket} · {region}")
            } else {
                format!("{proto} · {bucket}")
            }
        }
        ProtocolKind::Telegram => {
            let target = match bm.auth {
                gravbay_core::AuthMethod::Telegram {
                    chat_id: Some(id), ..
                } => format!("channel {id}"),
                _ => "Gravbay Drive".to_string(),
            };
            format!("{proto} · {target}")
        }
        _ => {
            let user = bm.username.trim();
            let port_suffix = if bm.port != bm.protocol.default_port() {
                format!(":{}", bm.port)
            } else {
                String::new()
            };
            if user.is_empty() {
                format!("{proto} · {}{port_suffix}", bm.host)
            } else {
                format!("{proto} · {user}@{}{port_suffix}", bm.host)
            }
        }
    }
}

/// Return `true` when bookmarks span at least two distinct non-empty groups.
pub fn should_group_bookmarks(bookmarks: &[Bookmark]) -> bool {
    let groups: BTreeSet<&str> = bookmarks
        .iter()
        .filter_map(|b| b.group.as_deref().map(str::trim).filter(|g| !g.is_empty()))
        .collect();
    groups.len() >= 2
}

/// Build the right-click / two-finger context menu for a sidebar bookmark row.
pub(crate) fn build_bookmark_menu(
    p: Palette,
    menu: PopupMenu,
    id: String,
    cb: Rc<SidebarCallbacks>,
) -> PopupMenu {
    let id_conn = id.clone();
    let id_tab = id.clone();
    let id_edit = id.clone();
    let id_dup = id.clone();
    let id_del = id;
    let c1 = cb.clone();
    let c2 = cb.clone();
    let c3 = cb.clone();
    let c4 = cb.clone();
    let c5 = cb;
    styled_menu(menu)
        .item(m3_menu_item(
            p,
            IconName::Server,
            "Connect",
            None,
            false,
            false,
            move |_, w, cx| (c1.on_connect)(id_conn.clone(), w, cx),
        ))
        .item(m3_menu_item(
            p,
            IconName::ExternalLink,
            "Open in new tab",
            None,
            false,
            false,
            move |_, w, cx| (c2.on_connect_new_tab)(id_tab.clone(), w, cx),
        ))
        .separator()
        .item(m3_menu_item(
            p,
            IconName::Pencil,
            "Edit",
            None,
            false,
            false,
            move |_, w, cx| (c3.on_edit_id)(id_edit.clone(), w, cx),
        ))
        .item(m3_menu_item(
            p,
            IconName::Copy,
            "Duplicate",
            None,
            false,
            false,
            move |_, w, cx| (c4.on_duplicate_id)(id_dup.clone(), w, cx),
        ))
        .separator()
        .item(m3_menu_item(
            p,
            IconName::Trash,
            "Remove",
            None,
            true,
            false,
            move |_, w, cx| (c5.on_delete_id)(id_del.clone(), w, cx),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravbay_core::AuthMethod;

    #[test]
    fn formats_subtitle_and_grouping_threshold() {
        let mut sftp = Bookmark::new(
            "1",
            "103.198.121.81",
            ProtocolKind::Sftp,
            "103.198.121.81",
            "root",
            AuthMethod::SshAgent,
        );
        sftp.port = 7557;
        sftp.group = Some("SSH Config".to_string());
        assert_eq!(bookmark_subtitle(&sftp), "SFTP · root@103.198.121.81:7557");
        assert!(!should_group_bookmarks(&[sftp.clone()]));

        let mut s3 = Bookmark::new(
            "2",
            "Minio",
            ProtocolKind::S3,
            "127.0.0.1",
            "key",
            AuthMethod::S3AccessKey {
                access_key_id: "key".to_string(),
            },
        );
        s3.bucket = Some("assets".to_string());
        s3.region = Some("ap-southeast-1".to_string());
        s3.group = Some("Storage".to_string());
        assert_eq!(bookmark_subtitle(&s3), "S3 · assets · ap-southeast-1");
        assert!(should_group_bookmarks(&[sftp, s3]));
    }
}
