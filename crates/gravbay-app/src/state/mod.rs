//! Application state modules for Gravbay M2.

pub mod bookmark_draft;
pub mod bookmarks;
pub mod browser;
pub mod chmod;
pub mod clipboard;
pub mod modal;
pub mod pool;
pub mod preview;
pub mod tabs;
pub mod telegram;
pub mod tree;

pub use bookmarks::BookmarksState;
pub use browser::{BrowserState, SortColumn, SortOrder};
pub use clipboard::RemoteClipboard;
pub use modal::{ActiveModal, BookmarkDraft, HostKeyPrompt, TextPromptKind, Toast, ToastKind};
pub use preview::PreviewState;
pub use tabs::TabManager;
