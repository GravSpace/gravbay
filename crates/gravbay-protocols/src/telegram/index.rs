//! Virtual folder tree, `O(k)` parent-child lookup, and `/Inbox` direct upload indexing.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath};
use serde::{Deserialize, Serialize};

use super::caption::CaptionMeta;

pub(super) const INBOX_DIR: &str = "/Inbox";

/// Return `true` for Gravbay manifest document filenames so they stay hidden from `/Inbox`.
pub(super) fn is_manifest_filename(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    matches!(l.as_str(), "gravbay_index.json" | "gravbay_index.json.gz" | "gravbay_index.db.gz" | "gravbay_index.db.gz.enc")
}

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
    /// True when indexed from a direct Telegram upload without a `gravbay:v1` caption.
    #[serde(default)]
    pub(super) unmanaged: bool,
    /// Sender bare user ID (used to allow contributors to delete only their own uploads).
    #[serde(default)]
    pub(super) sender_id: Option<i64>,
}

/// Serialized virtual filesystem index backed by a pinned manifest and local SQLite cache.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct DriveIndex {
    pub(super) version: u8,
    #[serde(default)]
    pub(super) last_synced_msg_id: i32,
    pub(super) folders: BTreeSet<String>,
    pub(super) files: BTreeMap<String, DriveFileMeta>,
    #[serde(skip)]
    children_dirs: HashMap<String, BTreeSet<String>>,
    #[serde(skip)]
    children_files: HashMap<String, BTreeSet<String>>,
    #[serde(skip)]
    known_msg_ids: HashSet<i32>,
}

impl PartialEq for DriveIndex {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.last_synced_msg_id == other.last_synced_msg_id
            && self.folders == other.folders
            && self.files == other.files
    }
}

impl Eq for DriveIndex {}

impl Default for DriveIndex {
    fn default() -> Self {
        let mut folders = BTreeSet::new();
        folders.insert("/".to_string());
        Self {
            version: 1,
            last_synced_msg_id: 0,
            folders,
            files: BTreeMap::new(),
            children_dirs: HashMap::new(),
            children_files: HashMap::new(),
            known_msg_ids: HashSet::new(),
        }
    }
}

fn split_parent_name(path: &str) -> Option<(&str, &str)> {
    if path == "/" {
        return None;
    }
    match path.rsplit_once('/') {
        Some(("", name)) if !name.is_empty() => Some(("/", name)),
        Some((parent, name)) if !name.is_empty() => Some((parent, name)),
        _ => None,
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0' | '\r' | '\n') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed.to_string()
    }
}

fn dedup_inbox_name(base: &str, msg_id: i32) -> String {
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            format!("{stem}-{msg_id}.{ext}")
        }
        _ => format!("{base}-{msg_id}"),
    }
}

impl DriveIndex {
    pub(super) fn from_json(bytes: &[u8]) -> CoreResult<Self> {
        let mut idx: Self = serde_json::from_slice(bytes).map_err(|e| CoreError::Connection {
            message: format!("failed to parse Telegram Drive manifest: {e}"),
        })?;
        idx.folders.insert("/".to_string());
        idx.rebuild_runtime_indexes();
        Ok(idx)
    }

    #[cfg(test)]
    pub(super) fn to_json(&self) -> CoreResult<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| CoreError::Connection {
            message: format!("failed to serialize Telegram Drive manifest: {e}"),
        })
    }

    /// Rebuild `O(k)` child lookup maps and message ID deduplication set.
    pub(super) fn rebuild_runtime_indexes(&mut self) {
        self.children_dirs.clear();
        self.children_files.clear();
        self.known_msg_ids.clear();
        for dir in &self.folders {
            if let Some((parent, name)) = split_parent_name(dir) {
                self.children_dirs
                    .entry(parent.to_string())
                    .or_default()
                    .insert(name.to_string());
            }
        }
        for (path, meta) in &self.files {
            if let Some((parent, name)) = split_parent_name(path) {
                self.children_files
                    .entry(parent.to_string())
                    .or_default()
                    .insert(name.to_string());
            }
            for part in &meta.parts {
                self.known_msg_ids.insert(part.message_id);
            }
        }
    }

    pub(super) fn has_message_id(&self, msg_id: i32) -> bool {
        self.known_msg_ids.contains(&msg_id)
    }

    /// Rebuild a virtual index from scanned `(message_id, caption_text)` pairs.
    #[cfg(test)]
    pub(super) fn rebuild_from_captions(messages: &[(i32, String)]) -> Self {
        let mut idx = Self::default();
        for (msg_id, text) in messages {
            if let Some(meta) = super::caption::parse_caption(text) {
                idx.merge_caption_part(*msg_id, &meta, None, None);
            }
        }
        idx
    }

    /// Merge one parsed `gravbay:v1` message part into the index; returns `true` if newly added.
    pub(super) fn merge_caption_part(
        &mut self,
        msg_id: i32,
        meta: &CaptionMeta,
        modified_unix: Option<i64>,
        sender_id: Option<i64>,
    ) -> bool {
        let Ok(path) = RemotePath::parse(&meta.path) else {
            return false;
        };
        let key = path.as_str().to_string();
        self.ensure_parents(&path);
        let entry = self
            .files
            .entry(key.clone())
            .or_insert_with(|| DriveFileMeta {
                size: meta.size,
                modified_unix,
                parts: Vec::new(),
                unmanaged: false,
                sender_id,
            });
        if entry.parts.iter().any(|p| p.index == meta.part || p.message_id == msg_id) {
            return false;
        }
        entry.parts.push(DrivePart {
            index: meta.part,
            message_id: msg_id,
            size: meta.part_size,
        });
        entry.parts.sort_by_key(|p| p.index);
        entry.size = entry.size.max(meta.size);
        if entry.modified_unix.is_none() {
            entry.modified_unix = modified_unix;
        }
        if entry.sender_id.is_none() {
            entry.sender_id = sender_id;
        }
        self.known_msg_ids.insert(msg_id);
        if let Some((parent, name)) = split_parent_name(&key) {
            self.children_files
                .entry(parent.to_string())
                .or_default()
                .insert(name.to_string());
        }
        true
    }

    /// Index a direct upload under `/Inbox` with stable dedup.
    pub(super) fn upsert_unmanaged_file(&mut self, msg_id: i32, raw_name: &str, size: u64, modified_unix: Option<i64>, sender_id: Option<i64>) -> bool {
        self.upsert_unmanaged_in_dir(INBOX_DIR, msg_id, raw_name, size, modified_unix, sender_id)
    }

    /// Index a direct upload into `dir` (e.g. `/Inbox` or a Forum topic folder).
    pub(super) fn upsert_unmanaged_in_dir(&mut self, dir: &str, msg_id: i32, raw_name: &str, size: u64, modified_unix: Option<i64>, sender_id: Option<i64>) -> bool {
        if self.known_msg_ids.contains(&msg_id) { return false; }
        let base = sanitize_filename(raw_name);
        let d = dir.trim_end_matches('/');
        let cand = format!("{d}/{base}");
        let key = if self.files.contains_key(&cand) { format!("{d}/{}", dedup_inbox_name(&base, msg_id)) } else { cand };
        if let Ok(folder_rp) = RemotePath::parse(d) { self.mkdir(&folder_rp); }
        self.files.insert(key.clone(), DriveFileMeta {
            size,
            modified_unix,
            parts: vec![DrivePart { index: 0, message_id: msg_id, size }],
            unmanaged: true,
            sender_id,
        });
        self.known_msg_ids.insert(msg_id);
        if let Some((parent, name)) = split_parent_name(&key) {
            self.children_files.entry(parent.to_string()).or_default().insert(name.to_string());
        }
        true
    }

    fn insert_folder_key(&mut self, key: String) -> bool {
        let inserted = self.folders.insert(key.clone());
        if inserted {
            if let Some((parent, name)) = split_parent_name(&key) {
                self.children_dirs
                    .entry(parent.to_string())
                    .or_default()
                    .insert(name.to_string());
            }
        }
        inserted
    }

    pub(super) fn ensure_parents(&mut self, path: &RemotePath) {
        let mut cur = path.parent();
        while let Some(dir) = cur {
            let inserted = self.insert_folder_key(dir.as_str().to_string());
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
        let mut entries = Vec::new();
        if let Some(subdirs) = self.children_dirs.get(key) {
            for name in subdirs {
                let child = dir.join(name)?;
                entries.push(RemoteEntry {
                    path: child,
                    name: name.clone(),
                    kind: EntryKind::Directory,
                    size: None,
                    modified: None,
                    permissions: None,
                    owner: None,
                });
            }
        }
        if let Some(files) = self.children_files.get(key) {
            for name in files {
                let child = dir.join(name)?;
                if let Some(meta) = self.files.get(child.as_str()) {
                    let modified = meta
                        .modified_unix
                        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0));
                    entries.push(RemoteEntry {
                        path: child,
                        name: name.clone(),
                        kind: EntryKind::File,
                        size: Some(meta.size),
                        modified,
                        permissions: None,
                        owner: None,
                    });
                }
            }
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
        self.insert_folder_key(path.as_str().to_string());
    }

    pub(super) fn upsert_file(&mut self, path: &RemotePath, meta: DriveFileMeta) -> Vec<i32> {
        self.ensure_parents(path);
        let key = path.as_str().to_string();
        for part in &meta.parts {
            self.known_msg_ids.insert(part.message_id);
        }
        if let Some((parent, name)) = split_parent_name(&key) {
            self.children_files
                .entry(parent.to_string())
                .or_default()
                .insert(name.to_string());
        }
        self.files
            .insert(key, meta)
            .map(|old| {
                old.parts
                    .into_iter()
                    .map(|p| {
                        self.known_msg_ids.remove(&p.message_id);
                        p.message_id
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn rename(&mut self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let old_key = from.as_str();
        let new_key = to.as_str();
        if let Some(meta) = self.files.remove(old_key) {
            self.ensure_parents(to);
            self.files.insert(new_key.to_string(), meta);
            self.rebuild_runtime_indexes();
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
        self.rebuild_runtime_indexes();
        Ok(())
    }

    /// Remove a file or folder and return Telegram message IDs to delete remotely.
    pub(super) fn remove(&mut self, path: &RemotePath, recursive: bool) -> CoreResult<Vec<i32>> {
        let key = path.as_str();
        if let Some(meta) = self.files.remove(key) {
            let ids = meta.parts.into_iter().map(|p| p.message_id).collect();
            self.rebuild_runtime_indexes();
            return Ok(ids);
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
        self.rebuild_runtime_indexes();
        Ok(msg_ids)
    }
}
