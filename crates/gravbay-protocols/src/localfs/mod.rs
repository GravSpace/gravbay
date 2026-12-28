//! Local filesystem `RemoteFs` adapter for Dual-Pane browsing and Storage Pools.

use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use gravbay_core::{
    Bookmark, CoreError, CoreResult, EntryKind, FsCapabilities, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter,
};
use tokio::fs::{self, File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// Sandboxed local filesystem backend rooted at a configured directory.
pub struct LocalFsClient {
    root: PathBuf,
}

impl LocalFsClient {
    /// Open a local directory from a `Bookmark` (`initial_path` or user home directory).
    pub fn connect(bookmark: &Bookmark) -> CoreResult<Self> {
        let raw = bookmark
            .initial_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let h = bookmark.host.trim();
                (!h.is_empty() && h != "localhost").then_some(h)
            });
        let root = match raw {
            Some(p) => expand_tilde(p),
            None => default_home_dir(),
        };
        let meta = std::fs::metadata(&root).map_err(|e| CoreError::Config {
            message: format!("Local folder '{}' is not accessible: {e}", root.display()),
        })?;
        if !meta.is_dir() {
            return Err(CoreError::Config {
                message: format!("Local path '{}' is not a directory", root.display()),
            });
        }
        Ok(Self {
            root: root.canonicalize().unwrap_or(root),
        })
    }

    /// Construct directly from a root directory path (useful in tests).
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Map a virtual [`RemotePath`] inside `self.root`, rejecting traversal components.
    pub fn resolve(&self, path: &RemotePath) -> CoreResult<PathBuf> {
        let rel = path.as_str().trim_start_matches('/');
        if rel.is_empty() {
            return Ok(self.root.clone());
        }
        let mut out = self.root.clone();
        for comp in Path::new(rel).components() {
            match comp {
                Component::Normal(seg) => out.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(CoreError::InvalidPath {
                        path: path.as_str().to_string(),
                        reason: "path traversal is not permitted in Local folder".to_string(),
                    });
                }
            }
        }
        Ok(out)
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return default_home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return default_home_dir().join(rest);
    }
    PathBuf::from(raw)
}

fn default_home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn map_io_err(path: &str, err: std::io::Error) -> CoreError {
    match err.kind() {
        std::io::ErrorKind::NotFound => CoreError::NotFound {
            path: path.to_string(),
        },
        std::io::ErrorKind::PermissionDenied => CoreError::PermissionDenied {
            path: path.to_string(),
        },
        _ => CoreError::Io(err),
    }
}

fn meta_to_entry(path: RemotePath, meta: &std::fs::Metadata) -> RemoteEntry {
    let kind = if meta.is_symlink() {
        EntryKind::Symlink
    } else if meta.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let name = if path.is_root() {
        "/".to_string()
    } else {
        path.file_name().to_string()
    };
    let modified = meta.modified().ok().map(DateTime::<Utc>::from);
    let size = (kind == EntryKind::File).then_some(meta.len());
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        Some(Permissions(meta.permissions().mode()))
    };
    #[cfg(not(unix))]
    let permissions = None;
    RemoteEntry {
        name,
        path,
        kind,
        size,
        modified,
        permissions,
        owner: None,
    }
}

struct LocalReader(File);

#[async_trait]
impl RemoteReader for LocalReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0_u8; max_len];
        let n = self.0.read(&mut buf).await.map_err(CoreError::Io)?;
        buf.truncate(n);
        Ok(buf)
    }
}

struct LocalWriter(File);

#[async_trait]
impl RemoteWriter for LocalWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        self.0.write_all(data).await.map_err(CoreError::Io)
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        self.0.flush().await.map_err(CoreError::Io)
    }
}

#[async_trait]
impl RemoteFs for LocalFsClient {
    fn protocol_name(&self) -> &'static str {
        "Local"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: cfg!(unix),
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: true,
            supports_rename: true,
            supports_write: true,
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let dir = self.resolve(path)?;
        let mut rd = fs::read_dir(&dir)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        let mut entries = Vec::new();
        while let Some(item) = rd.next_entry().await.map_err(CoreError::Io)? {
            let name = item.file_name().to_string_lossy().into_owned();
            let Ok(child_path) = path.join(&name) else {
                continue;
            };
            let Ok(meta) = item.metadata().await else {
                continue;
            };
            entries.push(meta_to_entry(child_path, &meta));
        }
        Ok(entries)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let target = self.resolve(path)?;
        let meta = fs::symlink_metadata(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        Ok(meta_to_entry(path.clone(), &meta))
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        let target = self.resolve(path)?;
        fs::create_dir_all(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        let src = self.resolve(from)?;
        let dst = self.resolve(to)?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).await.map_err(CoreError::Io)?;
        }
        fs::rename(&src, &dst)
            .await
            .map_err(|e| map_io_err(from.as_str(), e))
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let target = self.resolve(path)?;
        let meta = fs::symlink_metadata(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        if meta.is_dir() {
            if recursive {
                fs::remove_dir_all(&target).await
            } else {
                fs::remove_dir(&target).await
            }
        } else {
            fs::remove_file(&target).await
        }
        .map_err(|e| map_io_err(path.as_str(), e))
    }

    #[cfg(unix)]
    async fn chmod(&self, path: &RemotePath, permissions: Permissions) -> CoreResult<()> {
        use std::os::unix::fs::PermissionsExt;
        let target = self.resolve(path)?;
        let perms = std::fs::Permissions::from_mode(permissions.0);
        fs::set_permissions(&target, perms)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))
    }

    #[cfg(not(unix))]
    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "Local",
        })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let target = self.resolve(path)?;
        let mut f = File::open(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset)).await.map_err(CoreError::Io)?;
        }
        let mut buf = vec![0_u8; len];
        let n = f.read(&mut buf).await.map_err(CoreError::Io)?;
        buf.truncate(n);
        Ok(buf)
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        let target = self.resolve(path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).await.map_err(CoreError::Io)?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset)).await.map_err(CoreError::Io)?;
        }
        f.write_all(data).await.map_err(CoreError::Io)?;
        f.flush().await.map_err(CoreError::Io)
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let target = self.resolve(path)?;
        let mut f = File::open(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset)).await.map_err(CoreError::Io)?;
        }
        Ok(Some(Box::new(LocalReader(f))))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        offset: u64,
        truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let target = self.resolve(path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).await.map_err(CoreError::Io)?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(truncate)
            .open(&target)
            .await
            .map_err(|e| map_io_err(path.as_str(), e))?;
        if offset > 0 {
            f.seek(SeekFrom::Start(offset)).await.map_err(CoreError::Io)?;
        }
        Ok(Some(Box::new(LocalWriter(f))))
    }

    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("gravbay-localfs-{label}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("create temp");
        dir
    }

    #[tokio::test]
    async fn crud_and_stream_roundtrip() {
        let root = temp_dir("crud");
        let fs = LocalFsClient::new(root.clone());
        let dir = RemotePath::parse("/docs").expect("valid");
        fs.mkdir(&dir).await.expect("mkdir");
        let file = RemotePath::parse("/docs/hello.txt").expect("valid");
        fs.write_chunk(&file, 0, b"hello ").await.expect("write");
        let mut writer = fs
            .open_write(&file, 6, false)
            .await
            .expect("open_write")
            .expect("writer");
        writer.write_all(b"world").await.expect("write_all");
        writer.finish().await.expect("finish");

        let mut reader = fs
            .open_read(&file, 0)
            .await
            .expect("open_read")
            .expect("reader");
        let got = reader.read_next(64).await.expect("read_next");
        assert_eq!(got, b"hello world");

        let list = fs.list(&dir).await.expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "hello.txt");

        let renamed = RemotePath::parse("/docs/moved.txt").expect("valid");
        fs.rename(&file, &renamed).await.expect("rename");
        assert!(fs.stat(&renamed).await.is_ok());

        fs.remove(&dir, true).await.expect("remove");
        assert!(fs.stat(&dir).await.is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_parent_traversal() {
        let root = temp_dir("traversal");
        let fs = LocalFsClient::new(root.clone());
        let p1 = RemotePath::parse("/../etc/passwd").expect("normalized");
        let resolved1 = fs.resolve(&p1).expect("contained");
        assert!(resolved1.starts_with(&root));
        assert_eq!(resolved1, root.join("etc/passwd"));

        let p2 = RemotePath::parse("/docs/../../secret").expect("normalized");
        let resolved2 = fs.resolve(&p2).expect("contained");
        assert!(resolved2.starts_with(&root));
        assert_eq!(resolved2, root.join("secret"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
