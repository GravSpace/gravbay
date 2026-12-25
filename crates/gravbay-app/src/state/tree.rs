//! Lazy-loaded hierarchical folder tree state flattened for virtualized `uniform_list`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gravbay_core::{RemoteEntry, RemotePath};

/// View mode used by the main remote browser pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserViewMode {
    #[default]
    List,
    Tree,
}

/// One flattened row emitted by [`FolderTreeState::flatten_visible`].
#[derive(Debug, Clone)]
pub struct TreeRow {
    pub entry: RemoteEntry,
    pub depth: usize,
    pub expanded: bool,
    pub loading: bool,
}

#[derive(Debug, Clone, Default)]
struct TreeCache {
    key: (u64, u64, bool, String),
    rows: Arc<[TreeRow]>,
}

/// Caches expanded directory subtrees per tab without refetching unchanged folders.
#[derive(Debug, Clone, Default)]
pub struct FolderTreeState {
    expanded: HashSet<RemotePath>,
    children: HashMap<RemotePath, Vec<RemoteEntry>>,
    loading: HashSet<RemotePath>,
    epoch: u64,
    cache_rev: u64,
    cache: Option<TreeCache>,
}

impl FolderTreeState {
    /// Collapse if expanded, otherwise mark expanded. Returns `true` if caller should fetch children.
    pub fn toggle_expand(&mut self, path: &RemotePath) -> bool {
        self.cache_rev = self.cache_rev.wrapping_add(1);
        if self.expanded.remove(path) {
            return false;
        }
        self.expanded.insert(path.clone());
        !self.children.contains_key(path)
    }

    pub fn mark_loading(&mut self, path: &RemotePath) {
        self.loading.insert(path.clone());
        self.cache_rev = self.cache_rev.wrapping_add(1);
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn set_children_if_epoch(
        &mut self,
        epoch: u64,
        path: RemotePath,
        entries: Vec<RemoteEntry>,
    ) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.loading.remove(&path);
        self.children.insert(path, entries);
        self.cache_rev = self.cache_rev.wrapping_add(1);
        true
    }

    pub fn clear_loading(&mut self, path: &RemotePath) {
        self.loading.remove(path);
        self.cache_rev = self.cache_rev.wrapping_add(1);
    }

    /// Clear cached subtrees (e.g. when refreshing or switching server).
    pub fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.cache_rev = self.cache_rev.wrapping_add(1);
        self.expanded.clear();
        self.children.clear();
        self.loading.clear();
        self.cache = None;
    }

    /// Return a cached `Arc<[TreeRow]>`, recomputing only when inputs or expansion state change.
    pub fn flatten_visible_cached(
        &mut self,
        root_entries: &[RemoteEntry],
        entries_rev: u64,
        show_hidden: bool,
        filter: &str,
    ) -> Arc<[TreeRow]> {
        let query = filter.trim().to_lowercase();
        let key = (entries_rev, self.cache_rev, show_hidden, query.clone());
        if let Some(cached) = self.cache.as_ref() {
            if cached.key == key {
                return Arc::clone(&cached.rows);
            }
        }
        let mut out = Vec::new();
        self.walk_level(root_entries, 0, show_hidden, &query, &mut out);
        let rows: Arc<[TreeRow]> = Arc::from(out);
        self.cache = Some(TreeCache {
            key,
            rows: Arc::clone(&rows),
        });
        rows
    }

    /// Flatten `root_entries` and any expanded cached subdirectories in display order.
    #[cfg(test)]
    pub fn flatten_visible(
        &self,
        root_entries: &[RemoteEntry],
        show_hidden: bool,
        filter: &str,
    ) -> Vec<TreeRow> {
        let query = filter.trim().to_lowercase();
        let mut out = Vec::new();
        self.walk_level(root_entries, 0, show_hidden, &query, &mut out);
        out
    }

    fn walk_level(
        &self,
        entries: &[RemoteEntry],
        depth: usize,
        show_hidden: bool,
        query: &str,
        out: &mut Vec<TreeRow>,
    ) {
        let mut sorted: Vec<&RemoteEntry> = entries
            .iter()
            .filter(|e| show_hidden || !e.is_hidden())
            .collect();
        sorted.sort_by(|a, b| match (a.is_dir(), b.is_dir()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });

        for entry in sorted {
            let expanded = entry.is_dir() && self.expanded.contains(&entry.path);
            let loading = entry.is_dir() && self.loading.contains(&entry.path);
            let matches_query = query.is_empty() || entry.name.to_lowercase().contains(query);
            if matches_query || expanded {
                out.push(TreeRow {
                    entry: entry.clone(),
                    depth,
                    expanded,
                    loading,
                });
            }
            if expanded {
                if let Some(children) = self.children.get(&entry.path) {
                    self.walk_level(children, depth + 1, show_hidden, query, out);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gravbay_core::{EntryKind, RemoteEntry, RemotePath};

    use super::FolderTreeState;

    fn dir(path: &str) -> RemoteEntry {
        let p = RemotePath::parse(path).expect("path");
        RemoteEntry {
            name: p.file_name().to_string(),
            path: p,
            kind: EntryKind::Directory,
            size: None,
            modified: None,
            permissions: None,
            owner: None,
        }
    }

    fn file(path: &str) -> RemoteEntry {
        let p = RemotePath::parse(path).expect("path");
        RemoteEntry {
            name: p.file_name().to_string(),
            path: p,
            kind: EntryKind::File,
            size: Some(12),
            modified: None,
            permissions: None,
            owner: None,
        }
    }

    #[test]
    fn expands_caches_and_flattens_nested_entries() {
        let mut tree = FolderTreeState::default();
        let root = vec![file("/z.txt"), dir("/alpha"), file("/.hidden")];
        let initial = tree.flatten_visible(&root, false, "");
        assert_eq!(initial.len(), 2);
        assert_eq!(initial[0].entry.name, "alpha");
        assert_eq!(initial[0].depth, 0);

        let alpha = RemotePath::parse("/alpha").expect("path");
        assert!(tree.toggle_expand(&alpha));
        let epoch = tree.epoch();
        assert!(tree.set_children_if_epoch(epoch, alpha.clone(), vec![file("/alpha/notes.md")]));

        let expanded = tree.flatten_visible(&root, false, "");
        assert_eq!(expanded.len(), 3);
        assert_eq!(expanded[1].entry.name, "notes.md");
        assert_eq!(expanded[1].depth, 1);

        // Collapsing and re-expanding uses cache (returns false).
        assert!(!tree.toggle_expand(&alpha));
        assert!(!tree.toggle_expand(&alpha));
    }

    #[test]
    fn rejects_stale_children_after_clear() {
        let mut tree = FolderTreeState::default();
        let alpha = RemotePath::parse("/alpha").expect("path");
        let stale_epoch = tree.epoch();
        assert!(tree.toggle_expand(&alpha));
        tree.clear();
        assert!(!tree.set_children_if_epoch(stale_epoch, alpha, vec![file("/alpha/ghost.txt")]));
        assert!(tree.flatten_visible(&[], false, "").is_empty());
    }
}
