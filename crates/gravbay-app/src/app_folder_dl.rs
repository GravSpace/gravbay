//! Recursive remote folder download collector with bounded BFS traversal.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gravbay_core::{CoreResult, EntryKind, RemoteFs, RemotePath};

const MAX_DEPTH: usize = 10;
const MAX_ENTRIES: usize = 5_000;

/// One remote file mapped to its local destination path.
pub(crate) struct RemoteDownloadItem {
    pub(crate) remote: RemotePath,
    pub(crate) local: PathBuf,
    pub(crate) size: u64,
}

/// Output of scanning a remote folder tree before queueing downloads.
pub(crate) struct CollectDownloadResult {
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) items: Vec<RemoteDownloadItem>,
    pub(crate) truncated: bool,
}

/// Traverse `remote_root` in BFS order, mapping directories and files under `local_root`.
///
/// Symlinks are skipped to prevent loops. Traversal stops at `MAX_DEPTH` or `MAX_ENTRIES`.
pub(crate) async fn collect_remote_downloads(
    fs: Arc<dyn RemoteFs>,
    remote_root: RemotePath,
    local_root: PathBuf,
) -> CoreResult<CollectDownloadResult> {
    let mut dirs = vec![local_root.clone()];
    let mut items = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back((remote_root, local_root, 0usize));
    let mut truncated = false;

    while let Some((remote_dir, local_dir, depth)) = queue.pop_front() {
        let entries = fs.list(&remote_dir).await?;
        for entry in entries {
            let Some(local_child) = safe_local_child(&local_dir, &entry.name) else {
                continue;
            };
            match entry.kind {
                EntryKind::Directory => {
                    dirs.push(local_child.clone());
                    if depth < MAX_DEPTH && dirs.len() + items.len() < MAX_ENTRIES {
                        queue.push_back((entry.path, local_child, depth + 1));
                    } else {
                        truncated = true;
                    }
                }
                EntryKind::File => {
                    if items.len() >= MAX_ENTRIES {
                        truncated = true;
                        break;
                    }
                    items.push(RemoteDownloadItem {
                        remote: entry.path,
                        local: local_child,
                        size: entry.size.unwrap_or(0),
                    });
                }
                EntryKind::Symlink => {}
            }
        }
        if items.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
    }

    Ok(CollectDownloadResult {
        dirs,
        items,
        truncated,
    })
}

/// Build a safe single-segment child path under `parent`, rejecting traversal names.
pub(crate) fn safe_local_child(parent: &Path, name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return None;
    }
    Some(parent.join(trimmed))
}

/// Create all target local directories sequentially, ignoring already-existing dirs.
pub(crate) async fn ensure_local_dirs(dirs: Vec<PathBuf>) -> std::io::Result<()> {
    for dir in dirs {
        tokio::fs::create_dir_all(&dir).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::safe_local_child;
    use std::path::Path;

    #[test]
    fn rejects_traversal_and_separators() {
        let base = Path::new("/tmp/dl");
        assert!(safe_local_child(base, "..").is_none());
        assert!(safe_local_child(base, ".").is_none());
        assert!(safe_local_child(base, "").is_none());
        assert!(safe_local_child(base, "a/b").is_none());
        assert!(safe_local_child(base, r"a\b").is_none());
        assert_eq!(
            safe_local_child(base, "report.pdf"),
            Some(base.join("report.pdf"))
        );
    }
}
