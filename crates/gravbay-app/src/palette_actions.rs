//! Static Command Palette action list (extracted from `app_modals.rs`).

use crate::components::modals::PaletteAction;

pub(crate) const PALETTE_ACTIONS: &[PaletteAction] = &[
    PaletteAction {
        id: "new_bookmark",
        label: "New bookmark",
        shortcut: if cfg!(target_os = "macos") {
            "⌘N"
        } else {
            "Ctrl+N"
        },
    },
    PaletteAction {
        id: "new_pool",
        label: "New storage pool",
        shortcut: "",
    },
    PaletteAction {
        id: "batch_rename",
        label: "Batch rename files in folder…",
        shortcut: "",
    },
    PaletteAction {
        id: "format_preview",
        label: "Format preview (JSON / TOML / Markdown)",
        shortcut: "",
    },
    PaletteAction {
        id: "open_ssh_terminal",
        label: "Open SSH Terminal (SFTP)",
        shortcut: "",
    },
    PaletteAction {
        id: "ping_all",
        label: "Ping all server bookmarks",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_dual_pane",
        label: "Toggle dual-pane browser",
        shortcut: "",
    },
    PaletteAction {
        id: "folder_sync",
        label: "Sync active folder with another tab…",
        shortcut: "",
    },
    PaletteAction {
        id: "new_tab",
        label: "New tab",
        shortcut: if cfg!(target_os = "macos") {
            "⌘T"
        } else {
            "Ctrl+T"
        },
    },
    PaletteAction {
        id: "close_tab",
        label: "Close active tab",
        shortcut: if cfg!(target_os = "macos") {
            "⌘W"
        } else {
            "Ctrl+W"
        },
    },
    PaletteAction {
        id: "preview_selected",
        label: "Preview / edit selected file",
        shortcut: "Space",
    },
    PaletteAction {
        id: "get_info",
        label: "Get file info",
        shortcut: "",
    },
    PaletteAction {
        id: "edit_remote",
        label: "Edit selected file in default editor",
        shortcut: if cfg!(target_os = "macos") {
            "⌘E"
        } else {
            "Ctrl+E"
        },
    },
    PaletteAction {
        id: "import_ssh",
        label: "Import from ~/.ssh/config",
        shortcut: "",
    },
    PaletteAction {
        id: "filter",
        label: "Filter current folder",
        shortcut: "",
    },
    PaletteAction {
        id: "refresh",
        label: "Refresh current folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘R"
        } else {
            "Ctrl+R"
        },
    },
    PaletteAction {
        id: "toggle_hidden",
        label: "Toggle hidden files",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧H"
        } else {
            "Ctrl+Shift+H"
        },
    },
    PaletteAction {
        id: "new_folder",
        label: "Create new folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧N"
        } else {
            "Ctrl+Shift+N"
        },
    },
    PaletteAction {
        id: "copy_item",
        label: "Copy selected file or folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘C"
        } else {
            "Ctrl+C"
        },
    },
    PaletteAction {
        id: "paste_item",
        label: "Paste copied item here",
        shortcut: if cfg!(target_os = "macos") {
            "⌘V"
        } else {
            "Ctrl+V"
        },
    },
    PaletteAction {
        id: "copy_to_tabs",
        label: "Copy to multiple destinations…",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧V"
        } else {
            "Ctrl+Shift+V"
        },
    },
    PaletteAction {
        id: "copy_path",
        label: "Copy remote path",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧C"
        } else {
            "Ctrl+Shift+C"
        },
    },
    PaletteAction {
        id: "upload_files",
        label: "Upload files or folders…",
        shortcut: "",
    },
    PaletteAction {
        id: "download_selected",
        label: "Download selected file…",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_queue",
        label: "Toggle transfer queue",
        shortcut: if cfg!(target_os = "macos") {
            "⌘J"
        } else {
            "Ctrl+J"
        },
    },
    PaletteAction {
        id: "toggle_theme",
        label: "Toggle light / dark theme",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_density",
        label: "Toggle compact / comfortable rows",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_reduce_motion",
        label: "Toggle reduce motion",
        shortcut: "",
    },
    PaletteAction {
        id: "open_settings",
        label: "Open settings…",
        shortcut: "",
    },
    PaletteAction {
        id: "check_updates",
        label: "Check for updates…",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_auto_updates",
        label: "Toggle automatic update checks",
        shortcut: "",
    },
];
