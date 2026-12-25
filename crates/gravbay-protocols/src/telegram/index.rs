//! Virtual folder tree, pinned JSON manifest, and caption recovery for Telegram Drive.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};
use serde::{Deserialize, Serialize};

pub(super) const MANIFEST_FILENAME: &str = "gravbay_index.json";
pub(super) const CAPTION_PREFIX: &str = "gravbay:v1 ";

/// One uploaded Telegram message chunk belonging to a virtual file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct DrivePart {
    pub(super) index: u32,
    pub(super) message_id: i32,
    pub(super) size: u64,
}

/// Metadata for one virtual file stored across one or more Telegram messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct DriveFileMeta {
    pub(super) size: u64,
    #[serde(default)]
    pub(super) modified_unix: Option<i64>,
    pub(super) parts: Vec<DrivePart>,
}

/// Structured caption header stored alongside every uploaded file part for recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CaptionMeta {
    pub(super) path: String,
    pub(super) size: u64,
    pub(super) part: u32,
    pub(super) parts: u32,
    pub(super) part_size: u64,
}

/// Serialized virtual filesystem index stored as a pinned `gravbay_index.json` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct DriveIndex {
    pub(super) version: u8,
    pub(super) folders: BTreeSet<String>,
    pub(super) files: BTreeMap<String, DriveFileMeta>,
}

impl Default for DriveIndex {
    fn default() -> Self {
        let mut folders = BTreeSet::new();
        folders.insert("/".to_string());
        Self {
            version: 1,
            folders,
            files: BTreeMap::new(),
        }
    }
}

impl DriveIndex {
    pub(super) fn from_json(bytes: &[u8]) -> CoreResult<Self> {
        let mut idx: Self = serde_json::from_slice(bytes).map_err(|e| CoreError::Connection {
            message: format!("failed to parse Telegram Drive manifest: {e}"),
        })?;
        idx.folders.insert("/".to_string());
        Ok(idx)
    }

    pub(super) fn to_json(&self) -> CoreResult<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| CoreError::Connection {
            message: format!("failed to serialize Telegram Drive manifest: {e}"),
        })
    }

    pub(super) fn format_caption(meta: &CaptionMeta) -> String {
        let json = serde_json::to_string(meta).unwrap_or_default();
        format!("{CAPTION_PREFIX}{json}")
    }

    pub(super) fn parse_caption(text: &str) -> Option<CaptionMeta> {
        let rest = text.trim().strip_prefix(CAPTION_PREFIX)?;
        serde_json::from_str(rest).ok()
    }

    /// Rebuild a virtual index from scanned `(message_id, caption_text)` pairs.
    pub(super) fn rebuild_from_captions(messages: &[(i32, String)]) -> Self {
        let mut idx = Self::default();
        for (msg_id, text) in messages {
            let Some(meta) = Self::parse_caption(text) else {
                continue;
            };
            let Ok(path) = RemotePath::parse(&meta.path) else {
                continue;
            };
            idx.ensure_parents(&path);
            let entry = idx
                .files
                .entry(path.as_str().to_string())
                .or_insert_with(|| DriveFileMeta {
                    size: meta.size,
                    modified_unix: None,
                    parts: Vec::new(),
                });
            if !entry.parts.iter().any(|p| p.index == meta.part) {
                entry.parts.push(DrivePart {
                    index: meta.part,
                    message_id: *msg_id,
                    size: meta.part_size,
                });
            }
            entry.size = entry.size.max(meta.size);
        }
        for file in idx.files.values_mut() {
            file.parts.sort_by_key(|p| p.index);
        }
        idx
    }

    pub(super) fn ensure_parents(&mut self, path: &RemotePath) {
        let mut cur = path.parent();
        while let Some(dir) = cur {
            let inserted = self.folders.insert(dir.as_str().to_string());
            if !inserted || dir.is_root() {
                break;
            }
            cur = dir.parent();
        }
        self.folders.insert("/".to_string());
    }

    pub(super) fn list(&self, dir: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let key = dir.as_str();
        if !self.folders.contains(key) {
            return Err(CoreError::NotFound {
                path: key.to_string(),
            });
        }
        let prefix = if key == "/" {
            "/".to_string()
        } else {
            format!("{key}/")
        };
        let mut seen_dirs = BTreeSet::new();
        let mut entries = Vec::new();

        for folder in &self.folders {
            let Some(rest) = folder.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            if seen_dirs.insert(rest.to_string()) {
                let child = dir.join(rest)?;
                entries.push(RemoteEntry {
                    path: child,
                    name: rest.to_string(),
                    kind: EntryKind::Directory,
                    size: None,
                    modified: None,
                    permissions: None,
                    owner: None,
                });
            }
        }

        for (file_path, meta) in &self.files {
            let Some(rest) = file_path.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            let child = dir.join(rest)?;
            let modified = meta
                .modified_unix
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0));
            entries.push(RemoteEntry {
                path: child,
                name: rest.to_string(),
                kind: EntryKind::File,
                size: Some(meta.size),
                modified,
                permissions: None,
                owner: None,
            });
        }
        Ok(entries)
    }

    pub(super) fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let key = path.as_str();
        if self.folders.contains(key) {
            return Ok(RemoteEntry {
                path: path.clone(),
                name: if path.is_root() {
                    "/".to_string()
                } else {
                    path.file_name().to_string()
                },
                kind: EntryKind::Directory,
                size: None,
                modified: None,
                permissions: None,
                owner: None,
            });
        }
        let meta = self.files.get(key).ok_or_else(|| CoreError::NotFound {
            path: key.to_string(),
        })?;
        Ok(RemoteEntry {
            path: path.clone(),
            name: path.file_name().to_string(),
            kind: EntryKind::File,
            size: Some(meta.size),
            modified: meta
                .modified_unix
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0)),
            permissions: None,
            owner: None,
        })
    }

    pub(super) fn mkdir(&mut self, path: &RemotePath) {
        self.ensure_parents(path);
        self.folders.insert(path.as_str().to_string());
    }

    pub(super) fn upsert_file(&mut self, path: &RemotePath, meta: DriveFileMeta) -> Vec<i32> {
        self.ensure_parents(path);
        self.files
            .insert(path.as_str().to_string(), meta)
            .map(|old| old.parts.into_iter().map(|p| p.message_id).collect())
            .unwrap_or_default()
    }

    pub(super) fn rename(&mut self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let old_key = from.as_str();
        let new_key = to.as_str();
        if let Some(meta) = self.files.remove(old_key) {
            self.ensure_parents(to);
            self.files.insert(new_key.to_string(), meta);
            return Ok(());
        }
        if !self.folders.contains(old_key) {
            return Err(CoreError::NotFound {
                path: old_key.to_string(),
            });
        }
        let old_prefix = format!("{old_key}/");
        let moved_folders: Vec<String> = self
            .folders
            .iter()
            .filter(|f| *f == old_key || f.starts_with(&old_prefix))
            .cloned()
            .collect();
        for f in moved_folders {
            self.folders.remove(&f);
            let suffix = f.strip_prefix(old_key).unwrap_or("");
            self.folders.insert(format!("{new_key}{suffix}"));
        }
        let moved_files: Vec<(String, DriveFileMeta)> = self
            .files
            .iter()
            .filter(|(k, _)| k.starts_with(&old_prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (k, v) in moved_files {
            self.files.remove(&k);
            let suffix = k.strip_prefix(old_key).unwrap_or("");
            self.files.insert(format!("{new_key}{suffix}"), v);
        }
        self.ensure_parents(to);
        Ok(())
    }

    /// Remove a file or folder and return Telegram message IDs to delete remotely.
    pub(super) fn remove(&mut self, path: &RemotePath, recursive: bool) -> CoreResult<Vec<i32>> {
        let key = path.as_str();
        if let Some(meta) = self.files.remove(key) {
            return Ok(meta.parts.into_iter().map(|p| p.message_id).collect());
        }
        if !self.folders.contains(key) {
            return Err(CoreError::NotFound {
                path: key.to_string(),
            });
        }
        let prefix = format!("{key}/");
        let sub_files: Vec<String> = self
            .files
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        let sub_folders: Vec<String> = self
            .folders
            .iter()
            .filter(|f| f.starts_with(&prefix))
            .cloned()
            .collect();
        if !recursive && (!sub_files.is_empty() || !sub_folders.is_empty()) {
            return Err(CoreError::Connection {
                message: format!("directory {key} is not empty"),
            });
        }
        let mut msg_ids = Vec::new();
        for f in sub_files {
            if let Some(meta) = self.files.remove(&f) {
                msg_ids.extend(meta.parts.into_iter().map(|p| p.message_id));
            }
        }
        for d in sub_folders {
            self.folders.remove(&d);
        }
        self.folders.remove(key);
        Ok(msg_ids)
    }
}

#[cfg(test)]
mod tests {
    use gravbay_core::RemotePath;

    use super::{CaptionMeta, DriveFileMeta, DriveIndex, DrivePart};

    #[test]
    fn mkdir_upsert_list_rename_and_remove_work() {
        let mut idx = DriveIndex::default();
        let docs = RemotePath::parse("/Docs").unwrap_or_else(|_| RemotePath::root());
        idx.mkdir(&docs);
        let file = docs.join("notes.txt").unwrap_or_else(|_| RemotePath::root());
        idx.upsert_file(
            &file,
            DriveFileMeta {
                size: 42,
                modified_unix: Some(1_700_000_000),
                parts: vec![DrivePart {
                    index: 0,
                    message_id: 10,
                    size: 42,
                }],
            },
        );
        let listed = idx.list(&docs).unwrap_or_default();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "notes.txt");

        let renamed = RemotePath::parse("/Archive").unwrap_or_else(|_| RemotePath::root());
        assert!(idx.rename(&docs, &renamed).is_ok());
        assert_eq!(idx.list(&renamed).unwrap_or_default().len(), 1);

        let ids = idx.remove(&renamed, true).unwrap_or_default();
        assert_eq!(ids, vec![10]);
        assert!(idx.list(&RemotePath::root()).unwrap_or_default().is_empty());
    }

    #[test]
    fn caption_roundtrip_and_multipart_rebuild() {
        let c0 = DriveIndex::format_caption(&CaptionMeta {
            path: "/Videos/movie.mkv".to_string(),
            size: 5_000,
            part: 0,
            parts: 2,
            part_size: 3_000,
        });
        let c1 = DriveIndex::format_caption(&CaptionMeta {
            path: "/Videos/movie.mkv".to_string(),
            size: 5_000,
            part: 1,
            parts: 2,
            part_size: 2_000,
        });
        let idx = DriveIndex::rebuild_from_captions(&[(102, c1), (101, c0)]);
        let meta = idx.files.get("/Videos/movie.mkv");
        assert!(meta.is_some());
        if let Some(m) = meta {
            assert_eq!(m.size, 5_000);
            assert_eq!(m.parts.len(), 2);
            assert_eq!(m.parts[0].message_id, 101);
            assert_eq!(m.parts[1].message_id, 102);
        }
    }
}
