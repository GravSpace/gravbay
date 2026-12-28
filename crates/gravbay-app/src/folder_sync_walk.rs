//! Bounded iterative remote directory walker for recursive Folder Sync (`5c`).

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use gravbay_core::{CoreResult, EntryKind, RemoteEntry, RemoteFs, RemotePath};

pub(crate) const MAX_SYNC_DEPTH: usize = 8;
pub(crate) const MAX_SYNC_FILES: usize = 2_000;
pub(crate) const DEFAULT_EXCLUDES: &[&str] =
    &[".git", "node_modules", "target", ".DS_Store", "__pycache__"];

/// Join a `RemotePath` base with a relative forward-slash path (`"a/b/c.txt"`).
pub(crate) fn join_relative(base: &RemotePath, rel: &str) -> CoreResult<RemotePath> {
    let mut cur = base.clone();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        cur = cur.join(seg)?;
    }
    Ok(cur)
}

/// Ensure all parent directories for `rel_file` exist under `base`, skipping cached dirs.
pub(crate) async fn ensure_remote_parent(
    fs: &dyn RemoteFs,
    base: &RemotePath,
    rel_file: &str,
    created: &mut HashSet<String>,
) -> CoreResult<()> {
    let parts: Vec<&str> = rel_file.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 1 {
        return Ok(());
    }
    let mut acc = String::new();
    let mut cur = base.clone();
    for seg in &parts[..parts.len() - 1] {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        cur = cur.join(seg)?;
        if created.insert(acc.clone()) {
            if let Err(mkdir_err) = fs.mkdir(&cur).await {
                if !matches!(fs.stat(&cur).await, Ok(e) if e.is_dir()) {
                    created.remove(&acc);
                    return Err(mkdir_err);
                }
            }
        }
    }
    Ok(())
}

/// Iteratively collect files under `root`, storing each relative path in `entry.name`.
///
/// Returns `(files, truncated)` where `truncated` is `true` if `MAX_SYNC_FILES` or depth cap hit.
pub(crate) async fn walk_relative_files(
    fs: Arc<dyn RemoteFs>,
    root: RemotePath,
    ignore_defaults: bool,
) -> CoreResult<(Vec<RemoteEntry>, bool)> {
    let mut queue: VecDeque<(RemotePath, String, usize)> = VecDeque::new();
    queue.push_back((root, String::new(), 0));
    let mut files = Vec::new();
    let mut truncated = false;

    while let Some((dir, prefix, depth)) = queue.pop_front() {
        let entries = fs.list(&dir).await?;
        for entry in entries {
            if ignore_defaults && DEFAULT_EXCLUDES.contains(&entry.name.as_str()) {
                continue;
            }
            let rel = if prefix.is_empty() {
                entry.name.clone()
            } else {
                format!("{prefix}/{}", entry.name)
            };
            if entry.kind == EntryKind::Directory {
                if depth + 1 >= MAX_SYNC_DEPTH {
                    truncated = true;
                } else {
                    queue.push_back((entry.path, rel, depth + 1));
                }
            } else if entry.kind == EntryKind::File {
                if files.len() >= MAX_SYNC_FILES {
                    truncated = true;
                    return Ok((files, truncated));
                }
                let mut rel_entry = entry;
                rel_entry.name = rel;
                files.push(rel_entry);
            }
        }
    }

    Ok((files, truncated))
}

/// Create remote directories grouped by depth so parents exist before children; returns failure count.
pub(crate) async fn ensure_remote_dirs(
    fs: Arc<dyn RemoteFs>,
    mut dirs: Vec<RemotePath>,
) -> usize {
    if dirs.is_empty() {
        return 0;
    }
    let mut failed = 0_usize;
    dirs.sort_by_key(|d| d.as_str().bytes().filter(|&b| b == b'/').count());
    let mut start = 0_usize;
    while start < dirs.len() {
        let depth = dirs[start].as_str().bytes().filter(|&b| b == b'/').count();
        let mut end = start + 1;
        while end < dirs.len()
            && dirs[end].as_str().bytes().filter(|&b| b == b'/').count() == depth
        {
            end += 1;
        }
        for chunk in dirs[start..end].chunks(6) {
            let mut set = tokio::task::JoinSet::new();
            for dir in chunk {
                let fs_c = Arc::clone(&fs);
                let dir_c = dir.clone();
                set.spawn(async move {
                    if fs_c.mkdir(&dir_c).await.is_ok() {
                        return true;
                    }
                    fs_c.stat(&dir_c).await.is_ok_and(|e| e.is_dir())
                });
            }
            while let Some(res) = set.join_next().await {
                if !matches!(res, Ok(true)) {
                    failed += 1;
                }
            }
        }
        start = end;
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_nested_relative_paths() {
        let base = RemotePath::parse("/srv/app").expect("base");
        let full = join_relative(&base, "sub/dir/file.txt").expect("join");
        assert_eq!(full.as_str(), "/srv/app/sub/dir/file.txt");
    }

    #[test]
    fn computes_diff_with_excludes_and_mirror_delete() {
        use crate::app_folder_sync::{compute_folder_sync_diff_opts, SyncOp};
        let f = |n: &str, s: u64| RemoteEntry {
            name: n.to_string(),
            path: RemotePath::parse(&format!("/{n}")).expect("valid"),
            kind: EntryKind::File,
            size: Some(s),
            modified: None,
            permissions: None,
            owner: None,
        };
        let src = vec![f("a.txt", 10), f("b.txt", 20), f("c.txt", 30), f(".DS_Store", 6148)];
        let dst = vec![f("a.txt", 10), f("b.txt", 15), f("old.txt", 5)];
        let diff = compute_folder_sync_diff_opts(&src, &dst, true, true);
        assert_eq!(diff.len(), 4);
        assert!(diff.iter().all(|i| i.name != ".DS_Store"));
        assert_eq!(diff[0].op, SyncOp::Skip);
        assert_eq!(diff[1].op, SyncOp::Update);
        assert_eq!(diff[2].op, SyncOp::Copy);
        assert_eq!(diff[3].op, SyncOp::Delete);
        let safe = compute_folder_sync_diff_opts(&src, &dst, true, false);
        assert!(safe.iter().all(|i| i.op != SyncOp::Delete));
    }
}
