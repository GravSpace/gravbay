//! Bookmark subtitle formatting, auto-grouping threshold, and context menu builder.

use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    div, px, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled,
};
use gravbay_core::{Bookmark, ProtocolKind};

use crate::components::chrome_ui::{m3_menu_item, styled_menu};
use crate::components::sidebar::SidebarCallbacks;
use crate::state::tabs::BookmarkConnState;
use crate::theme::Palette;

/// Format a concise secondary line for a bookmark row (e.g. `SFTP · root@10.0.0.1:7557`).
pub fn bookmark_subtitle(bm: &Bookmark) -> String {
    let proto = bm.protocol.display_name();
    match bm.protocol {
        ProtocolKind::S3 => {
            let bucket = bm
                .bucket
                .as_deref()
                .filter(|b| !b.trim().is_empty())
                .unwrap_or("All buckets");
            if let Some(region) = bm.region.as_deref().filter(|r| !r.is_empty()) {
                format!("{proto} · {bucket} · {region}")
            } else {
                format!("{proto} · {bucket}")
            }
        }
        ProtocolKind::Local => {
            let path = bm
                .initial_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or("~");
            format!("{proto} · {path}")
        }
        ProtocolKind::Telegram => {
            let (target, encrypted) = match bm.auth {
                gravbay_core::AuthMethod::Telegram {
                    target,
                    chat_id,
                    encrypt_files,
                    ..
                } => (
                    if target == gravbay_core::TelegramTarget::SavedMessages {
                        "Saved Messages".to_string()
                    } else if let Some(id) = chat_id {
                        if target == gravbay_core::TelegramTarget::Supergroup {
                            format!("supergroup {id}")
                        } else {
                            format!("channel {id}")
                        }
                    } else if target == gravbay_core::TelegramTarget::Supergroup {
                        "Gravbay Drive · Group".to_string()
                    } else {
                        "Gravbay Drive".to_string()
                    },
                    encrypt_files,
                ),
                _ => ("Gravbay Drive".to_string(), false),
            };
            if encrypted {
                format!("{proto} · {target} · Encrypted")
            } else {
                format!("{proto} · {target}")
            }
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
    conn_state: BookmarkConnState,
    show_access: bool,
    cb: Rc<SidebarCallbacks>,
) -> PopupMenu {
    let mut menu = styled_menu(menu);
    match conn_state {
        BookmarkConnState::Connected { active } => {
            if !active {
                let id_open = id.clone();
                let c_open = cb.clone();
                menu = menu.item(m3_menu_item(
                    p,
                    IconName::FolderOpen,
                    "Open tab",
                    None,
                    false,
                    false,
                    move |_, w, cx| (c_open.on_connect)(id_open.clone(), w, cx),
                ));
            }
            if show_access {
                let id_acc = id.clone();
                let c_acc = cb.clone();
                menu = menu.item(m3_menu_item(
                    p,
                    IconName::ShieldUser,
                    "Manage access…",
                    None,
                    false,
                    false,
                    move |_, w, cx| (c_acc.on_manage_access)(id_acc.clone(), w, cx),
                ));
            }
            let id_disc = id.clone();
            let c_disc = cb.clone();
            menu = menu.item(m3_menu_item(
                p,
                IconName::Close,
                "Disconnect",
                None,
                false,
                false,
                move |_, w, cx| (c_disc.on_disconnect)(id_disc.clone(), w, cx),
            ));
        }
        BookmarkConnState::Disconnected => {
            let id_re = id.clone();
            let c_re = cb.clone();
            let id_disc = id.clone();
            let c_disc = cb.clone();
            menu = menu
                .item(m3_menu_item(
                    p,
                    IconName::RefreshCw,
                    "Reconnect",
                    None,
                    false,
                    false,
                    move |_, w, cx| (c_re.on_reconnect)(id_re.clone(), w, cx),
                ))
                .item(m3_menu_item(
                    p,
                    IconName::Close,
                    "Disconnect",
                    None,
                    false,
                    false,
                    move |_, w, cx| (c_disc.on_disconnect)(id_disc.clone(), w, cx),
                ));
        }
        BookmarkConnState::Idle => {
            let id_conn = id.clone();
            let c_conn = cb.clone();
            menu = menu.item(m3_menu_item(
                p,
                IconName::Server,
                "Connect",
                None,
                false,
                false,
                move |_, w, cx| (c_conn.on_connect)(id_conn.clone(), w, cx),
            ));
        }
    }

    let id_tab = id.clone();
    let id_edit = id.clone();
    let id_dup = id.clone();
    let id_enc = id.clone();
    let id_del = id;
    let c2 = cb.clone();
    let c3 = cb.clone();
    let c4 = cb.clone();
    let c_enc = cb.clone();
    let c5 = cb;
    menu.item(m3_menu_item(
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
    .item(m3_menu_item(
        p,
        IconName::Shield,
        "Encrypt via Pool",
        None,
        false,
        false,
        move |_, w, cx| (c_enc.on_encrypt_pool_id)(id_enc.clone(), w, cx),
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

/// Collapse state for the sidebar `Pinned` section and its bookmark groups.
pub struct SidebarCollapseState<'a> {
    pub pinned_collapsed: bool,
    pub collapsed_groups: &'a HashSet<String>,
}

/// Render the quiet empty-state card inside `Pinned`.
pub(crate) fn empty_bookmarks_card(p: Palette) -> impl IntoElement {
    div()
        .mx(px(4.0))
        .px(px(12.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .rounded(px(10.0))
        .bg(p.bg_pill_idle)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_secondary)
                .child("No pinned servers"),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child("Click + or import ~/.ssh/config."),
        )
}

/// Render the collapsible `Pinned` section title button.
pub(crate) fn pinned_toggle_label(
    p: Palette,
    count: usize,
    collapsed: bool,
    on_toggle: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let chevron = if collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let label = if collapsed && count > 0 {
        format!("Pinned ({count})")
    } else {
        "Pinned".to_string()
    };
    div()
        .id("bm-pinned-toggle")
        .px(px(4.0))
        .py(px(3.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(6.0))
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_toggle(w, cx))
        .child(crate::icons::icon(chevron, 12.0, p.text_muted))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(label),
        )
}

/// Render a collapsible group label inside the sidebar `Pinned` list.
pub(crate) fn group_toggle_header(
    p: Palette,
    group_name: String,
    count: usize,
    collapsed: bool,
    on_toggle: impl Fn(String, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let key = group_name.clone();
    let chevron = if collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    div()
        .id(SharedString::from(format!("bm-grp-{group_name}")))
        .mt(px(6.0))
        .mb(px(2.0))
        .px(px(8.0))
        .py(px(3.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .rounded(px(6.0))
        .hover(move |s| s.bg(p.bg_hover))
        .cursor_pointer()
        .on_click(move |_, w, cx| on_toggle(key.clone(), w, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .min_w(px(0.0))
                .child(crate::icons::icon(chevron, 11.5, p.text_muted))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_muted)
                        .truncate()
                        .child(group_name),
                ),
        )
        .child(
            div()
                .text_size(px(10.0))
                .text_color(p.text_muted)
                .child(count.to_string()),
        )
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
