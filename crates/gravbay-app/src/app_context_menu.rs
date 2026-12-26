//! Right-click / macOS two-finger context menu builders styled with Material You items.

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{ClipboardItem, Context, WeakEntity};
use gravbay_core::RemoteEntry;

use crate::app::GravbayApp;
use crate::app_ops::spawn_list_dir;
use crate::components::chrome_ui::{m3_menu_item, styled_menu};
use crate::state::{ActiveModal, TextPromptKind, Toast};
use crate::theme::Palette;

/// Permission editing mode exposed by the connected backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryPermMode {
    Posix,
    S3Acl,
    Unsupported(&'static str),
}

/// Capability flags shared by file-row and browser-pane context menus.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MenuCaps {
    pub(crate) has_clipboard: bool,
    pub(crate) supports_write: bool,
    pub(crate) supports_rename: bool,
}

/// Populate the context menu for a file or folder row.
pub(crate) fn build_entry_menu(
    p: Palette,
    menu: PopupMenu,
    entry: RemoteEntry,
    perm_mode: EntryPermMode,
    caps: MenuCaps,
    view: WeakEntity<GravbayApp>,
) -> PopupMenu {
    let menu = styled_menu(menu);
    let is_dir = entry.is_dir();
    let v_open = view.clone();
    let e_open = entry.clone();
    let has_clipboard = caps.has_clipboard;
    let supports_write = caps.supports_write;
    let supports_rename = caps.supports_rename;

    let mut menu = if is_dir {
        menu.item(m3_menu_item(
            p,
            IconName::FolderOpen,
            "Open folder",
            Some("↵"),
            false,
            false,
            move |_, _, cx| {
                let e = e_open.clone();
                let _ = v_open.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.select_entry(e.clone());
                    spawn_list_dir(app, e.path, true, cx);
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::FolderPlus,
            "New folder",
            None,
            false,
            !supports_rename,
            {
                let v = view.clone();
                move |_, w, cx| {
                    let _ = v.update(cx, |app, cx| {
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
                }
            },
        ))
    } else {
        let v_prev = view.clone();
        let e_prev = entry.clone();
        let v_edit = view.clone();
        let e_edit = entry.clone();
        let v_ext = view.clone();
        let e_ext = entry.clone();
        let v_dl = view.clone();
        let e_dl = entry.clone();
        menu.item(m3_menu_item(
            p,
            IconName::Eye,
            "Preview",
            Some("Space"),
            false,
            false,
            move |_, _, cx| {
                let e = e_prev.clone();
                let _ = v_prev.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.select_entry(e.clone());
                    app.open_preview(e, false, cx);
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::Pencil,
            "Edit in-app",
            None,
            false,
            !supports_write,
            move |_, _, cx| {
                let e = e_edit.clone();
                let _ = v_edit.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.select_entry(e.clone());
                    app.open_preview(e, true, cx);
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::ExternalLink,
            "Edit externally",
            None,
            false,
            false,
            move |_, _, cx| {
                let e = e_ext.clone();
                let _ = v_ext.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.select_entry(e);
                    app.start_remote_edit(cx);
                });
            },
        ))
        .item(m3_menu_item(
            p,
            IconName::Download,
            "Download",
            None,
            false,
            false,
            move |_, _, cx| {
                let e = e_dl.clone();
                let _ = v_dl.update(cx, |app, cx| {
                    app.tabs.active_mut().browser.select_entry(e);
                    app.prompt_download_selected(cx);
                });
            },
        ))
    };

    let v_ren = view.clone();
    let e_ren = entry.clone();
    menu = menu.separator().item(m3_menu_item(
        p,
        IconName::SquarePen,
        "Rename",
        Some("F2"),
        false,
        !supports_rename,
        move |_, w, cx| {
            let e = e_ren.clone();
            let _ = v_ren.update(cx, |app, cx| {
                app.tabs.active_mut().browser.select_entry(e.clone());
                app.open_prompt(
                    ActiveModal::TextPrompt {
                        kind: TextPromptKind::Rename { from: e.path },
                    },
                    "New name",
                    &e.name,
                    w,
                    cx,
                );
            });
        },
    ));

    let (perm_label, perm_hint, perm_disabled) = match perm_mode {
        EntryPermMode::Posix => ("Permissions (chmod)", None, false),
        EntryPermMode::S3Acl => ("Object access (ACL)", None, false),
        EntryPermMode::Unsupported(proto) => ("Permissions", Some(proto), true),
    };
    let v_mod = view.clone();
    let e_mod = entry.clone();
    menu = menu.item(m3_menu_item(
        p,
        IconName::Shield,
        perm_label,
        perm_hint,
        false,
        perm_disabled,
        move |_, w, cx| {
            let e = e_mod.clone();
            let _ = v_mod.update(cx, |app, cx| {
                app.tabs.active_mut().browser.select_entry(e.clone());
                app.open_chmod_modal(e, w, cx);
            });
        },
    ));

    let (copy_hint, paste_hint, copy_path_hint, copy_to_hint, del_hint) =
        if cfg!(target_os = "macos") {
            (Some("⌘C"), Some("⌘V"), Some("⌘⇧C"), Some("⌘⇧V"), Some("⌘⌫"))
        } else {
            (
                Some("Ctrl+C"),
                Some("Ctrl+V"),
                Some("Ctrl+Shift+C"),
                Some("Ctrl+Shift+V"),
                Some("Del"),
            )
        };

    let v_copy_item = view.clone();
    let e_copy_item = entry.clone();
    let v_paste = view.clone();
    let e_paste = entry.clone();
    let v_copy_to = view.clone();
    let e_copy_to = entry.clone();
    let v_copy = view.clone();
    let e_copy = entry.clone();
    let v_info = view.clone();
    let e_info = entry.clone();
    let v_del = view;
    let e_del = entry;

    let paste_label = if is_dir {
        "Paste into folder"
    } else {
        "Paste here"
    };

    menu.item(m3_menu_item(
        p,
        IconName::Copy,
        "Copy",
        copy_hint,
        false,
        false,
        move |_, _, cx| {
            let e = e_copy_item.clone();
            let _ = v_copy_item.update(cx, |app, cx| {
                app.copy_entry_to_clipboard(e, cx);
            });
        },
    ))
    .item(m3_menu_item(
        p,
        IconName::ClipboardPaste,
        paste_label,
        paste_hint,
        false,
        !(has_clipboard && supports_write),
        move |_, _, cx| {
            let e = e_paste.clone();
            let _ = v_paste.update(cx, |app, cx| {
                if e.is_dir() {
                    app.paste_clipboard_into(e.path, cx);
                } else {
                    let parent = e
                        .path
                        .parent()
                        .unwrap_or_else(|| app.tabs.active().browser.current_path.clone());
                    app.paste_clipboard_into(parent, cx);
                }
            });
        },
    ))
    .item(m3_menu_item(
        p,
        IconName::FolderInput,
        "Copy to destinations…",
        copy_to_hint,
        false,
        false,
        move |_, w, cx| {
            let e = e_copy_to.clone();
            let _ = v_copy_to.update(cx, |app, cx| {
                app.open_copy_to_modal(Some(e), w, cx);
            });
        },
    ))
    .item(m3_menu_item(
        p,
        IconName::Link,
        "Copy path",
        copy_path_hint,
        false,
        false,
        move |_, _, cx| {
            let path = e_copy.path.to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
            let _ = v_copy.update(cx, |app, cx| {
                app.show_toast(Toast::success(format!("Copied {path}")));
                cx.notify();
            });
        },
    ))
    .item(m3_menu_item(
        p,
        IconName::Info,
        "Get info",
        None,
        false,
        false,
        move |_, _, cx| {
            let e = e_info.clone();
            let _ = v_info.update(cx, |app, cx| {
                app.tabs.active_mut().browser.select_entry(e.clone());
                app.open_info_modal(e);
                cx.notify();
            });
        },
    ))
    .separator()
    .item(m3_menu_item(
        p,
        IconName::Trash,
        "Delete",
        del_hint,
        true,
        !supports_write,
        move |_, _, cx| {
            let e = e_del.clone();
            let _ = v_del.update(cx, |app, cx| {
                app.tabs.active_mut().browser.select_entry(e.clone());
                app.modal = Some(ActiveModal::ConfirmDelete {
                    is_dir: e.is_dir(),
                    path: e.path,
                    name: e.name,
                });
                cx.notify();
            });
        },
    ))
}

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
    let v_hid = view;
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
            !(connected && supports_rename),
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

pub(crate) fn weak_app(cx: &Context<GravbayApp>) -> WeakEntity<GravbayApp> {
    cx.weak_entity()
}
