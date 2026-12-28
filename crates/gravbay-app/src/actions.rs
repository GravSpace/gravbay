//! Keyboard actions and default bindings for Gravbay.

use gpui_kit::{actions, KeyBinding};

actions!(
    gravbay,
    [
        ToggleCommandPalette,
        FocusFilter,
        ToggleHiddenFiles,
        RefreshDir,
        NewFolder,
        RenameSelected,
        DeleteSelected,
        CopyRemotePath,
        CopyRemoteItem,
        PasteRemoteItem,
        CopyToTabs,
        ToggleTreeView,
        NewBookmark,
        NewTab,
        CloseTab,
        EditSelected,
        PreviewSelected,
        SavePreview,
        ToggleTheme,
        ToggleTransferPanel,
        GoBack,
        GoForward,
        SelectNext,
        SelectPrev,
        OpenSelected,
        CloseModal,
    ]
);

/// Return default keyboard bindings registered at application startup.
pub fn default_keybindings() -> Vec<KeyBinding> {
    let browser_ctx = Some("FileBrowser");
    #[cfg(target_os = "macos")]
    let platform = vec![
        KeyBinding::new("cmd-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("cmd-k", ToggleCommandPalette, None),
        KeyBinding::new("cmd-f", FocusFilter, None),
        KeyBinding::new("cmd-shift-h", ToggleHiddenFiles, None),
        KeyBinding::new("cmd-r", RefreshDir, None),
        KeyBinding::new("cmd-shift-n", NewFolder, None),
        KeyBinding::new("cmd-n", NewBookmark, None),
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-e", EditSelected, browser_ctx),
        KeyBinding::new("cmd-s", SavePreview, None),
        KeyBinding::new("cmd-c", CopyRemoteItem, browser_ctx),
        KeyBinding::new("cmd-v", PasteRemoteItem, browser_ctx),
        KeyBinding::new("cmd-shift-c", CopyRemotePath, browser_ctx),
        KeyBinding::new("cmd-shift-v", CopyToTabs, browser_ctx),
        KeyBinding::new("cmd-[", GoBack, None),
        KeyBinding::new("cmd-]", GoForward, None),
        KeyBinding::new("cmd-j", ToggleTransferPanel, None),
    ];
    #[cfg(not(target_os = "macos"))]
    let platform = vec![
        KeyBinding::new("ctrl-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("ctrl-k", ToggleCommandPalette, None),
        KeyBinding::new("ctrl-f", FocusFilter, None),
        KeyBinding::new("ctrl-shift-h", ToggleHiddenFiles, None),
        KeyBinding::new("ctrl-r", RefreshDir, None),
        KeyBinding::new("ctrl-shift-n", NewFolder, None),
        KeyBinding::new("ctrl-n", NewBookmark, None),
        KeyBinding::new("ctrl-t", NewTab, None),
        KeyBinding::new("ctrl-w", CloseTab, None),
        KeyBinding::new("ctrl-e", EditSelected, browser_ctx),
        KeyBinding::new("ctrl-s", SavePreview, None),
        KeyBinding::new("ctrl-c", CopyRemoteItem, browser_ctx),
        KeyBinding::new("ctrl-v", PasteRemoteItem, browser_ctx),
        KeyBinding::new("ctrl-shift-c", CopyRemotePath, browser_ctx),
        KeyBinding::new("ctrl-shift-v", CopyToTabs, browser_ctx),
        KeyBinding::new("ctrl-[", GoBack, None),
        KeyBinding::new("ctrl-]", GoForward, None),
        KeyBinding::new("ctrl-j", ToggleTransferPanel, None),
    ];
    let mut keys = platform;
    keys.extend([
        KeyBinding::new("down", SelectNext, browser_ctx),
        KeyBinding::new("up", SelectPrev, browser_ctx),
        KeyBinding::new("enter", OpenSelected, browser_ctx),
        KeyBinding::new("space", PreviewSelected, browser_ctx),
        KeyBinding::new("escape", CloseModal, None),
    ]);
    keys
}
