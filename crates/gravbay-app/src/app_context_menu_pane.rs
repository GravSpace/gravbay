//! Empty browser-pane context menu builder (extracted from `app_context_menu.rs`).

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::WeakEntity;

use crate::app::GravbayApp;
use crate::app_context_menu::MenuCaps;
use crate::app_ops::spawn_list_dir;
use crate::components::chrome_ui::{m3_menu_item, styled_menu};
use crate::state::{ActiveModal, TextPromptKind};
use crate::theme::Palette;

/// Populate the context menu for empty browser area.
pub(crate) fn build_pane_menu(
    p: Palette,
    menu: PopupMenu,
    connected: bool,
    show_hidden: bool,
    caps: MenuCaps,
    view: WeakEntity<GravbayApp>,
) -> PopupMenu {
    let has_clipboard = caps.has_clipboard;
    let supports_write = caps.supports_write;
    let supports_rename = caps.supports_rename;
    let paste_hint = if cfg!(target_os = "macos") {
        Some("⌘V")
    } else {
        Some("Ctrl+V")
    };
    let v_new = view.clone();
    let v_up = view.clone();
    let v_paste = view.clone();
    let v_ref = view.clone();
    let v_ssh = view.clone();
    let v_hid = view;
    let is_sftp = caps.is_sftp;
    styled_menu(menu)
        .item(m3_menu_item(
            p,
            IconName::ClipboardPaste,
            "Paste here",
            paste_hint,
            false,
            !(connected && has_clipboard && supports_write),
            move |_, _, cx| {
                let _ = v_paste.update(cx, |app, cx| app.paste_clipboard_here(cx));
            },
        ))
        .separator()
        .item(m3_menu_item(
            p,
            IconName::FolderPlus,
            "New folder",
            None,
            false,
            !(connected && supports_write && supports_rename),
            move |_, w, cx| {
                let _ = v_new.update(cx, |app, cx| {
                    app.open_prompt(
                        ActiveModal::TextPrompt {
                            kind: TextPromptKind::NewFolder,
                        },
                        "Folder name",
                        "",
                        w,
                        cx,
                    );
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::Upload,
            "Upload files…",
            None,
            false,
            !(connected && supports_write),
            move |_, _, cx| {
                let _ = v_up.update(cx, |app, cx| app.prompt_upload_files(cx));
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::RefreshCw,
            "Refresh",
            None,
            false,
            !connected,
            move |_, _, cx| {
                let _ = v_ref.update(cx, |app, cx| {
                    let path = app.tabs.active().browser.current_path.clone();
                    spawn_list_dir(app, path, false, cx);
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::Server,
            "Open SSH Terminal",
            None,
            false,
            !(connected && is_sftp),
            move |_, _, cx| {
                let _ = v_ssh.update(cx, |app, cx| {
                    app.open_ssh_terminal_active(cx);
                });
            },
        ))
        .separator()
        .item(m3_menu_item(
            p,
            IconName::Eye,
            if show_hidden {
                "Hide dotfiles"
            } else {
                "Show hidden files"
            },
            None,
            false,
            false,
            move |_, _, cx| {
                let _ = v_hid.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.toggle_hidden();
                    cx.notify();
                });
            },
        ))
}
