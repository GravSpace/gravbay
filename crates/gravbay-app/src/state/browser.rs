//! File browser state: entries, sorting, filtering, hidden files, and navigation history.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gravbay_core::{RemoteEntry, RemotePath};

/// Sortable columns in the browser details view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Size,
    Modified,
    Permissions,
}

/// Column sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortOrder {
    pub fn toggled(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Active tab/folder browsing state.
#[derive(Debug, Clone)]
pub struct BrowserState {
    pub current_path: RemotePath,
    pub path_input: String,
    pub editing_path: bool,
    pub entries: Arc<Vec<RemoteEntry>>,
    pub visible_indices: Arc<Vec<usize>>,
    pub entries_rev: u64,
    pub selected_index: Option<usize>,
    pub selected_tree_entry: Option<RemoteEntry>,
    pub filter: String,
    pub show_hidden: bool,
    pub sort_column: SortColumn,
    pub sort_order: SortOrder,
    pub loading: bool,
    pub recent_highlight: Option<(RemotePath, u64, Instant)>,
    highlight_seq: u64,
    history: Vec<RemotePath>,
    history_pos: usize,
}

impl BrowserState {
    pub fn new(show_hidden: bool) -> Self {
        let root = RemotePath::root();
        Self {
            path_input: root.to_string(),
            current_path: root.clone(),
            editing_path: false,
            entries: Arc::new(Vec::new()),
            visible_indices: Arc::new(Vec::new()),
            entries_rev: 0,
            selected_index: None,
            selected_tree_entry: None,
            filter: String::new(),
            show_hidden,
            sort_column: SortColumn::Name,
            sort_order: SortOrder::Asc,
            loading: false,
            recent_highlight: None,
            highlight_seq: 0,
            history: vec![root],
            history_pos: 0,
        }
    }

    /// Briefly highlight a newly created, renamed, or pasted entry inside the list.
    pub fn mark_highlight(&mut self, path: RemotePath) {
        self.highlight_seq = self.highlight_seq.wrapping_add(1);
        self.recent_highlight = Some((path, self.highlight_seq, Instant::now()));
    }

    /// Return `(path, seq)` if a recent highlight is still within its fade window.
    pub fn active_highlight(&self) -> Option<(&RemotePath, u64)> {
        let (path, seq, at) = self.recent_highlight.as_ref()?;
        (at.elapsed() < Duration::from_millis(1200)).then_some((path, *seq))
    }

    /// Replace entries for a loaded folder and recompute the filtered/sorted view.
    pub fn set_folder(&mut self, path: RemotePath, entries: Vec<RemoteEntry>, push_history: bool) {
        self.current_path = path.clone();
        self.path_input = path.to_string();
        self.editing_path = false;
        self.entries = Arc::new(entries);
        self.entries_rev = self.entries_rev.wrapping_add(1);
        self.selected_index = None;
        self.selected_tree_entry = None;
        self.loading = false;
        if push_history && self.history.get(self.history_pos) != Some(&path) {
            self.history.truncate(self.history_pos + 1);
            self.history.push(path);
            self.history_pos = self.history.len() - 1;
        }
        self.recompute_visible();
    }

    /// Clear all loaded entries and reset selection.
    pub fn clear(&mut self) {
        self.entries = Arc::new(Vec::new());
        self.visible_indices = Arc::new(Vec::new());
        self.entries_rev = self.entries_rev.wrapping_add(1);
        self.selected_index = None;
        self.selected_tree_entry = None;
    }

    /// Update metadata for a single entry after an in-app save without refetching.
    pub fn update_entry_meta(&mut self, path: &RemotePath, size: u64, modified: DateTime<Utc>) {
        if let Some(entry) = Arc::make_mut(&mut self.entries)
            .iter_mut()
            .find(|e| &e.path == path)
        {
            entry.size = Some(size);
            entry.modified = Some(modified);
            self.entries_rev = self.entries_rev.wrapping_add(1);
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history_pos > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_pos + 1 < self.history.len()
    }

    pub fn go_back(&mut self) -> Option<RemotePath> {
        if !self.can_go_back() {
            return None;
        }
        self.history_pos -= 1;
        self.history.get(self.history_pos).cloned()
    }

    pub fn go_forward(&mut self) -> Option<RemotePath> {
        if !self.can_go_forward() {
            return None;
        }
        self.history_pos += 1;
        self.history.get(self.history_pos).cloned()
    }

    pub fn toggle_sort(&mut self, column: SortColumn) {
        if self.sort_column == column {
            self.sort_order = self.sort_order.toggled();
        } else {
            self.sort_column = column;
            self.sort_order = SortOrder::Asc;
        }
        self.recompute_visible();
    }

    pub fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.recompute_visible();
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.recompute_visible();
    }

    pub fn select_entry(&mut self, entry: RemoteEntry) {
        self.selected_index = self
            .visible_indices
            .iter()
            .position(|&raw| self.entries.get(raw).is_some_and(|e| e.path == entry.path));
        self.selected_tree_entry = Some(entry);
    }

    pub fn select_visible_index(&mut self, vis_idx: usize) {
        self.selected_index = Some(vis_idx);
        self.selected_tree_entry = None;
    }

    pub fn selected_entry(&self) -> Option<&RemoteEntry> {
        if let Some(entry) = self.selected_tree_entry.as_ref() {
            return Some(entry);
        }
        let vis = self.selected_index?;
        let raw_idx = *self.visible_indices.get(vis)?;
        self.entries.get(raw_idx)
    }

    pub fn move_selection(&mut self, delta: isize) {
        self.selected_tree_entry = None;
        if self.visible_indices.is_empty() {
            self.selected_index = None;
            return;
        }
        let max_idx = self.visible_indices.len() - 1;
        let current = self.selected_index.unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, max_idx as isize) as usize;
        self.selected_index = Some(next);
    }

    /// Recompute visible indices (directories grouped first, then active column sort).
    pub fn recompute_visible(&mut self) {
        let query = self.filter.trim().to_lowercase();
        let mut indices: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.show_hidden || !entry.is_hidden())
            .filter(|(_, entry)| query.is_empty() || entry.name.to_lowercase().contains(&query))
            .map(|(idx, _)| idx)
            .collect();

        let col = self.sort_column;
        let order = self.sort_order;
        indices.sort_by(|&a, &b| {
            let ea = &self.entries[a];
            let eb = &self.entries[b];
            match (ea.is_dir(), eb.is_dir()) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
            let cmp = compare_entries(ea, eb, col);
            match order {
                SortOrder::Asc => cmp,
                SortOrder::Desc => cmp.reverse(),
            }
        });

        self.visible_indices = Arc::new(indices);
        if self
            .selected_index
            .is_some_and(|i| i >= self.visible_indices.len())
        {
            self.selected_index = None;
        }
    }
}

fn compare_entries(a: &RemoteEntry, b: &RemoteEntry, col: SortColumn) -> Ordering {
    match col {
        SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        SortColumn::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
        SortColumn::Modified => a.modified.cmp(&b.modified),
        SortColumn::Permissions => a
            .permissions
            .map(|p| p.0)
            .unwrap_or(0)
            .cmp(&b.permissions.map(|p| p.0).unwrap_or(0)),
    }
}

#[cfg(test)]
mod tests {
    use gravbay_core::{EntryKind, RemoteEntry, RemotePath};

    use super::{BrowserState, SortColumn};

    fn entry(name: &str, kind: EntryKind, size: u64) -> RemoteEntry {
        RemoteEntry {
            path: RemotePath::root().join(name).expect("path"),
            name: name.to_string(),
            kind,
            size: Some(size),
            modified: None,
            permissions: None,
            owner: None,
        }
    }

    #[test]
    fn groups_dirs_first_and_filters_hidden_and_query() {
        let mut state = BrowserState::new(false);
        state.set_folder(
            RemotePath::root(),
            vec![
                entry("zebra.txt", EntryKind::File, 30),
                entry(".env", EntryKind::File, 10),
                entry("assets", EntryKind::Directory, 0),
                entry("alpha.txt", EntryKind::File, 90),
            ],
            false,
        );
        assert_eq!(state.visible_indices.len(), 3);
        assert_eq!(state.entries[state.visible_indices[0]].name, "assets");
        assert_eq!(state.entries[state.visible_indices[1]].name, "alpha.txt");

        state.toggle_sort(SortColumn::Size);
        assert_eq!(state.entries[state.visible_indices[1]].name, "zebra.txt");

        state.toggle_hidden();
        assert_eq!(state.visible_indices.len(), 4);

        state.set_filter("alp".to_string());
        assert_eq!(state.visible_indices.len(), 1);
    }

    #[test]
    fn sorts_ten_thousand_entries_under_two_seconds() {
        let start = std::time::Instant::now();
        let entries: Vec<RemoteEntry> = (0..10_000)
            .map(|i| entry(&format!("file_{i:05}.bin"), EntryKind::File, i))
            .collect();
        let mut state = BrowserState::new(true);
        state.set_folder(RemotePath::root(), entries, false);
        assert_eq!(state.visible_indices.len(), 10_000);
        assert!(start.elapsed().as_millis() < 2000);
    }
}
