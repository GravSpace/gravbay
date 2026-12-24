//! Remote clipboard state and multi-destination copy selection model.

use std::sync::Arc;

use gravbay_core::{RemoteEntry, RemoteFs, RemotePath};

/// Copied remote entry held in memory for Paste (`⌘V`) or multi-destination Copy to…
#[derive(Clone)]
pub struct RemoteClipboard {
    pub source_label: String,
    pub source_fs: Arc<dyn RemoteFs>,
    pub entry: RemoteEntry,
}

/// One selectable destination path inside the `Copy to…` modal.
#[derive(Debug, Clone)]
pub struct CopyTarget {
    pub id: u64,
    pub tab_id: u64,
    pub label: String,
    pub protocol_name: &'static str,
    pub path_text: String,
    pub selected: bool,
}

/// Lightweight metadata describing one connected tab that can receive extra paths.
#[derive(Debug, Clone)]
pub struct ConnectedTabOption {
    pub tab_id: u64,
    pub label: String,
    pub protocol_name: &'static str,
    pub current_path: String,
}

/// Inline subfolder picker state for one destination row inside `Copy to…`.
#[derive(Debug, Clone)]
pub struct FolderPickerState {
    pub target_id: u64,
    pub tab_id: u64,
    pub dir: RemotePath,
    pub subfolders: Vec<RemoteEntry>,
    pub loading: bool,
    pub search_query: String,
    pub search_results: Vec<RemotePath>,
    pub search_active: bool,
    pub searching: bool,
    pub search_seq: u64,
    pub error: Option<String>,
}

impl FolderPickerState {
    /// Return current-level subfolders matching `search_query` (case-insensitive).
    pub fn filtered_subfolders(&self) -> Vec<&RemoteEntry> {
        let needle = self.search_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return self.subfolders.iter().collect();
        }
        self.subfolders
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().contains(&needle))
            .collect()
    }
}

/// Editable draft state for the multi-destination `Copy to…` dialog.
#[derive(Debug, Clone)]
pub struct CopyToDraft {
    pub entry_name: String,
    pub is_dir: bool,
    pub source_label: String,
    pub targets: Vec<CopyTarget>,
    pub tab_options: Vec<ConnectedTabOption>,
    pub picker: Option<FolderPickerState>,
    pub overwrite: bool,
    pub next_target_id: u64,
}

impl CopyToDraft {
    /// Toggle whether destination row `target_id` is included in the copy fan-out.
    pub fn toggle_target(&mut self, target_id: u64) {
        if let Some(target) = self.targets.iter_mut().find(|t| t.id == target_id) {
            target.selected = !target.selected;
        }
    }

    /// Update the editable remote path text for destination row `target_id`.
    pub fn update_path(&mut self, target_id: u64, path_text: String) {
        if let Some(target) = self.targets.iter_mut().find(|t| t.id == target_id) {
            target.path_text = path_text;
        }
    }

    /// Append an additional destination path row targeting `tab_id`.
    pub fn add_path_for_tab(&mut self, tab_id: u64) -> Option<u64> {
        let opt = self.tab_options.iter().find(|t| t.tab_id == tab_id)?;
        let id = self.next_target_id;
        self.next_target_id += 1;
        self.targets.push(CopyTarget {
            id,
            tab_id: opt.tab_id,
            label: opt.label.clone(),
            protocol_name: opt.protocol_name,
            path_text: opt.current_path.clone(),
            selected: true,
        });
        Some(id)
    }

    /// Remove an extra destination row while keeping at least one row present.
    pub fn remove_target(&mut self, target_id: u64) -> bool {
        if self.targets.len() <= 1 {
            return false;
        }
        let before = self.targets.len();
        self.targets.retain(|t| t.id != target_id);
        if self
            .picker
            .as_ref()
            .is_some_and(|p| p.target_id == target_id)
        {
            self.picker = None;
        }
        self.targets.len() < before
    }

    /// Return how many destination rows are currently checked.
    pub fn selected_count(&self) -> usize {
        self.targets.iter().filter(|t| t.selected).count()
    }

    /// Select or deselect all destination rows.
    pub fn set_all_selected(&mut self, selected: bool) {
        for target in &mut self.targets {
            target.selected = selected;
        }
    }

    /// Validate all selected rows and return parsed `(tab_id, label, RemotePath)` tuples.
    pub fn resolve_selected(&self) -> Result<Vec<(u64, String, RemotePath)>, String> {
        let mut out = Vec::new();
        for target in &self.targets {
            if !target.selected {
                continue;
            }
            let raw = target.path_text.trim();
            let parsed = RemotePath::parse(if raw.is_empty() { "/" } else { raw })
                .map_err(|_| format!("Invalid path for {}: \"{raw}\"", target.label))?;
            out.push((target.tab_id, target.label.clone(), parsed));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_draft() -> CopyToDraft {
        CopyToDraft {
            entry_name: "report.pdf".to_string(),
            is_dir: false,
            source_label: "Minio".to_string(),
            targets: vec![CopyTarget {
                id: 1,
                tab_id: 10,
                label: "Minio".to_string(),
                protocol_name: "S3",
                path_text: "/media/ads".to_string(),
                selected: true,
            }],
            tab_options: vec![ConnectedTabOption {
                tab_id: 10,
                label: "Minio".to_string(),
                protocol_name: "S3",
                current_path: "/media/ads".to_string(),
            }],
            picker: None,
            overwrite: true,
            next_target_id: 2,
        }
    }

    #[test]
    fn supports_multiple_editable_paths_per_tab() {
        let mut draft = sample_draft();
        let id2 = draft.add_path_for_tab(10).expect("added");
        assert_eq!(id2, 2);
        draft.update_path(id2, "/archive/2026".to_string());
        assert_eq!(draft.selected_count(), 2);

        let resolved = draft.resolve_selected().expect("valid paths");
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].2.as_str(), "/media/ads");
        assert_eq!(resolved[1].2.as_str(), "/archive/2026");

        assert!(draft.remove_target(id2));
        assert_eq!(draft.targets.len(), 1);
        assert!(!draft.remove_target(1));
    }

    #[test]
    fn rejects_invalid_destination_path() {
        let mut draft = sample_draft();
        draft.update_path(1, "bad\0path".to_string());
        assert!(draft.resolve_selected().is_err());
    }

    #[test]
    fn filters_loaded_subfolders_case_insensitively() {
        let entry = |name: &str| RemoteEntry {
            name: name.to_string(),
            path: RemotePath::parse(&format!("/media/{name}")).expect("path"),
            kind: gravbay_core::EntryKind::Directory,
            size: None,
            modified: None,
            permissions: None,
            owner: None,
        };
        let pk = FolderPickerState {
            target_id: 1,
            tab_id: 10,
            dir: RemotePath::parse("/media").expect("dir"),
            subfolders: vec![entry("Ads"), entry("Banners"), entry("Videos")],
            loading: false,
            search_query: "ban".to_string(),
            search_results: Vec::new(),
            search_active: false,
            searching: false,
            search_seq: 0,
            error: None,
        };
        let names: Vec<&str> = pk
            .filtered_subfolders()
            .into_iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, vec!["Banners"]);
    }
}
