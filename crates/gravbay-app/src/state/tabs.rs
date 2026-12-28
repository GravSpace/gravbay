//! Multi-tab session state (`DESIGN.md` §6).
//!
//! `shortcut:` Dragging a tab out into a new OS window is deferred post-beta;
//! beta supports open, switch, and close within one window.

use std::collections::HashMap;
use std::sync::Arc;

use gravbay_core::{Bookmark, RemoteFs};

use crate::state::tree::{BrowserViewMode, FolderTreeState};
use crate::state::BrowserState;

/// Connection status of a single tab's remote session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabConnState {
    Idle,
    Connected,
    Disconnected,
}

/// Aggregate connection status of a bookmark across all open tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkConnState {
    Idle,
    Connected { active: bool },
    Disconnected,
}

impl BookmarkConnState {
    pub fn is_connected(self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    pub fn is_active_connected(self) -> bool {
        matches!(self, Self::Connected { active: true })
    }

    pub fn is_disconnected(self) -> bool {
        matches!(self, Self::Disconnected)
    }
}

/// One independent connection tab holding its own session and browser state.
pub struct SessionTab {
    pub id: u64,
    pub bookmark: Option<Bookmark>,
    pub fs: Option<Arc<dyn RemoteFs>>,
    /// Set when a backend drops or a retried request fails, covering stateless HTTP protocols too.
    pub session_lost: bool,
    pub browser: BrowserState,
    pub tree: FolderTreeState,
    pub view_mode: BrowserViewMode,
    pub status_text: String,
    pub quota: Option<gravbay_core::StorageQuota>,
}

impl SessionTab {
    pub fn empty(id: u64, show_hidden: bool) -> Self {
        Self {
            id,
            bookmark: None,
            fs: None,
            session_lost: false,
            browser: BrowserState::new(show_hidden),
            tree: FolderTreeState::default(),
            view_mode: BrowserViewMode::List,
            status_text: "Ready".to_string(),
            quota: None,
        }
    }

    pub fn conn_state(&self) -> TabConnState {
        match self.fs.as_ref() {
            None => TabConnState::Idle,
            Some(fs) if self.session_lost || !fs.is_connected() => TabConnState::Disconnected,
            Some(_) => TabConnState::Connected,
        }
    }

    pub fn label(&self) -> &str {
        self.bookmark
            .as_ref()
            .map(|b| b.name.as_str())
            .unwrap_or("New tab")
    }
}

/// Manages open connection tabs and the currently active tab ID.
pub struct TabManager {
    tabs: Vec<SessionTab>,
    active_id: u64,
    next_id: u64,
}

impl TabManager {
    pub fn new(show_hidden: bool) -> Self {
        Self {
            tabs: vec![SessionTab::empty(1, show_hidden)],
            active_id: 1,
            next_id: 2,
        }
    }

    pub fn tabs(&self) -> &[SessionTab] {
        &self.tabs
    }

    pub fn active_id(&self) -> u64 {
        self.active_id
    }

    pub fn active(&self) -> &SessionTab {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_id)
            .unwrap_or(&self.tabs[0])
    }

    pub fn active_mut(&mut self) -> &mut SessionTab {
        let id = self.active_id;
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            &mut self.tabs[pos]
        } else {
            &mut self.tabs[0]
        }
    }

    pub fn by_id(&self, id: u64) -> Option<&SessionTab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn by_id_mut(&mut self, id: u64) -> Option<&mut SessionTab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open_tab(&mut self, show_hidden: bool) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(SessionTab::empty(id, show_hidden));
        self.active_id = id;
        id
    }

    pub fn switch_to(&mut self, id: u64) -> bool {
        if self.tabs.iter().any(|t| t.id == id) {
            self.active_id = id;
            true
        } else {
            false
        }
    }

    /// Close `id`, returning the closed remote session (if any) so caller can close it.
    /// Closing the last remaining tab resets it to a blank disconnected tab.
    pub fn close_tab(&mut self, id: u64, show_hidden: bool) -> Option<Arc<dyn RemoteFs>> {
        let pos = self.tabs.iter().position(|t| t.id == id)?;
        if self.tabs.len() == 1 {
            let prev_fs = self.tabs[0].fs.take();
            self.tabs[0] = SessionTab::empty(id, show_hidden);
            return prev_fs;
        }
        let removed = self.tabs.remove(pos);
        if self.active_id == id {
            let next_pos = pos.saturating_sub(1).min(self.tabs.len() - 1);
            self.active_id = self.tabs[next_pos].id;
        }
        removed.fs
    }

    /// Close every tab associated with `bookmark_id`, returning their sessions for async close.
    pub fn close_bookmark_tabs(
        &mut self,
        bookmark_id: &str,
        show_hidden: bool,
    ) -> Vec<Arc<dyn RemoteFs>> {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.bookmark.as_ref().is_some_and(|b| b.id == bookmark_id))
            .map(|t| t.id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.close_tab(id, show_hidden))
            .collect()
    }

    /// Return the best open tab ID for `bookmark_id`, preferring a live connected tab.
    pub fn find_tab_by_bookmark(&self, bookmark_id: &str) -> Option<u64> {
        self.tabs
            .iter()
            .find(|t| {
                t.bookmark.as_ref().is_some_and(|b| b.id == bookmark_id)
                    && t.conn_state() == TabConnState::Connected
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|t| t.bookmark.as_ref().is_some_and(|b| b.id == bookmark_id))
            })
            .map(|t| t.id)
    }

    /// Derive connection state per bookmark ID across all open tabs.
    pub fn bookmark_conn_states(&self) -> HashMap<String, BookmarkConnState> {
        let mut states: HashMap<String, BookmarkConnState> = HashMap::new();
        for tab in &self.tabs {
            let Some(bm) = tab.bookmark.as_ref() else {
                continue;
            };
            let next = match tab.conn_state() {
                TabConnState::Connected => BookmarkConnState::Connected {
                    active: tab.id == self.active_id,
                },
                TabConnState::Disconnected => BookmarkConnState::Disconnected,
                TabConnState::Idle => continue,
            };
            states
                .entry(bm.id.clone())
                .and_modify(|cur| *cur = merge_bookmark_state(*cur, next))
                .or_insert(next);
        }
        states
    }

    /// Flip `session_lost` on any tab whose underlying transport reported disconnection.
    pub fn sync_disconnected_states(&mut self) -> bool {
        let mut changed = false;
        for tab in &mut self.tabs {
            if !tab.session_lost && tab.fs.as_ref().is_some_and(|fs| !fs.is_connected()) {
                tab.session_lost = true;
                tab.status_text = "Disconnected".to_string();
                changed = true;
            }
        }
        changed
    }
}

fn merge_bookmark_state(a: BookmarkConnState, b: BookmarkConnState) -> BookmarkConnState {
    match (a, b) {
        (BookmarkConnState::Connected { active: true }, _)
        | (_, BookmarkConnState::Connected { active: true }) => {
            BookmarkConnState::Connected { active: true }
        }
        (BookmarkConnState::Connected { .. }, _) | (_, BookmarkConnState::Connected { .. }) => {
            BookmarkConnState::Connected { active: false }
        }
        (BookmarkConnState::Disconnected, _) | (_, BookmarkConnState::Disconnected) => {
            BookmarkConnState::Disconnected
        }
        _ => BookmarkConnState::Idle,
    }
}

#[cfg(test)]
#[path = "tabs_conn_tests.rs"]
mod tabs_conn_tests;

#[cfg(test)]
mod tests {
    use super::TabManager;

    #[test]
    fn open_switch_and_close_tabs() {
        let mut mgr = TabManager::new(false);
        assert_eq!(mgr.tabs().len(), 1);
        let t2 = mgr.open_tab(false);
        assert_eq!(mgr.active_id(), t2);
        assert_eq!(mgr.tabs().len(), 2);
        assert!(mgr.switch_to(1));
        assert_eq!(mgr.active_id(), 1);
        let _ = mgr.close_tab(t2, false);
        assert_eq!(mgr.tabs().len(), 1);
        assert_eq!(mgr.active_id(), 1);
    }

    #[test]
    fn closing_active_tab_selects_neighbor() {
        let mut mgr = TabManager::new(false);
        let t2 = mgr.open_tab(false);
        let t3 = mgr.open_tab(false);
        mgr.switch_to(t2);
        mgr.close_tab(t2, false);
        assert_eq!(mgr.active_id(), 1);
        assert!(mgr.switch_to(t3));
    }

    #[test]
    fn closing_last_tab_resets_to_empty() {
        let mut mgr = TabManager::new(true);
        mgr.active_mut().status_text = "Connected".to_string();
        mgr.close_tab(1, true);
        assert_eq!(mgr.tabs().len(), 1);
        assert_eq!(mgr.active().status_text, "Ready");
        assert!(mgr.active().browser.show_hidden);
    }
}
