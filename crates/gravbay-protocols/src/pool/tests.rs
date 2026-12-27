//! Unit tests for Storage Pool routing, encryption modes, virtual folders, and manual sync.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use gravbay_core::{
    CoreError, CoreResult, EntryKind, FsCapabilities, Permissions, PoolEncryptionMode,
    PoolEncryptionSettings, PoolMemberConfig, RemoteEntry, RemoteFs, RemotePath, RemoteReader,
    RemoteWriter, RoutingPolicy, SecretString, StoragePool,
};

use crate::crypto::is_encrypted_prefix;

use super::{ConnectedPoolMember, PoolClient, PoolIndex};

#[derive(Default)]
struct MockBackend {
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

struct MockWriter {
    store: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    key: String,
    buf: Vec<u8>,
}

#[async_trait]
impl RemoteWriter for MockWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        self.buf.extend_from_slice(data);
        Ok(())
    }
    async fn finish(self: Box<Self>) -> CoreResult<()> {
        self.store.lock().expect("lock").insert(self.key, self.buf);
        Ok(())
    }
}

struct MockReader {
    data: Vec<u8>,
    pos: usize,
}

#[async_trait]
impl RemoteReader for MockReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if self.pos >= self.data.len() {
            return Ok(Vec::new());
        }
        let end = (self.pos + max_len).min(self.data.len());
        let out = self.data[self.pos..end].to_vec();
        self.pos = end;
        Ok(out)
    }
}

#[async_trait]
impl RemoteFs for MockBackend {
    fn protocol_name(&self) -> &'static str {
        "Mock"
    }
    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: true,
            supports_resume_upload: false,
            supports_rename: true,
            supports_write: true,
        }
    }
    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }
    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        let prefix = format!("{}/", path.as_str().trim_end_matches('/'));
        let map = self.files.lock().expect("lock");
        let mut out = Vec::new();
        for (k, v) in map.iter() {
            if let Some(rest) = k.strip_prefix(&prefix) {
                if !rest.contains('/') {
                    out.push(RemoteEntry {
                        name: rest.to_string(),
                        path: RemotePath::parse(k)?,
                        kind: EntryKind::File,
                        size: Some(v.len() as u64),
                        modified: None,
                        permissions: None,
                        owner: None,
                    });
                }
            }
        }
        Ok(out)
    }
    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        let map = self.files.lock().expect("lock");
        let data = map
            .get(path.as_str())
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        Ok(RemoteEntry {
            name: path.file_name().to_string(),
            path: path.clone(),
            kind: EntryKind::File,
            size: Some(data.len() as u64),
            modified: None,
            permissions: None,
            owner: None,
        })
    }
    async fn mkdir(&self, _path: &RemotePath) -> CoreResult<()> {
        Ok(())
    }
    async fn rename(&self, _from: &RemotePath, _to: &RemotePath) -> CoreResult<()> {
        Ok(())
    }
    async fn remove(&self, path: &RemotePath, _recursive: bool) -> CoreResult<()> {
        self.files.lock().expect("lock").remove(path.as_str());
        Ok(())
    }
    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Ok(())
    }
    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let map = self.files.lock().expect("lock");
        let data = map.get(path.as_str()).cloned().unwrap_or_default();
        let start = (offset as usize).min(data.len());
        let end = (start + len).min(data.len());
        Ok(data[start..end].to_vec())
    }
    async fn write_chunk(&self, _path: &RemotePath, _offset: u64, _data: &[u8]) -> CoreResult<()> {
        Ok(())
    }
    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let map = self.files.lock().expect("lock");
        let data = map
            .get(path.as_str())
            .cloned()
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        let start = (offset as usize).min(data.len());
        Ok(Some(Box::new(MockReader {
            data: data[start..].to_vec(),
            pos: 0,
        })))
    }
    async fn open_write_sized(
        &self,
        path: &RemotePath,
        _offset: u64,
        _truncate: bool,
        _resume: Option<&gravbay_core::MultipartResumeState>,
        _total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        Ok(Some(Box::new(MockWriter {
            store: Arc::clone(&self.files),
            key: path.as_str().to_string(),
            buf: Vec::new(),
        })))
    }
    async fn close(&self) -> CoreResult<()> {
        Ok(())
    }
}

fn make_member(id: &str, label: &str, limit: Option<u64>, priority: u32) -> (ConnectedPoolMember, Arc<MockBackend>) {
    let backend = Arc::new(MockBackend::default());
    let mut cfg = PoolMemberConfig::new(id, priority);
    cfg.quota_limit_bytes = limit;
    (
        ConnectedPoolMember {
            config: cfg,
            label: label.to_string(),
            member_self_encrypted: false,
            fs: backend.clone(),
        },
        backend,
    )
}

#[tokio::test]
async fn routes_content_and_names_encrypted_and_roundtrips() {
    let (m1, b1) = make_member("a", "BucketA", Some(10_000), 1);
    let (m2, b2) = make_member("b", "BucketB", Some(50_000), 2);
    let pool = StoragePool::new("p1", "Main Pool");
    let enc = PoolEncryptionSettings {
        mode: PoolEncryptionMode::ContentAndNames,
        chunk_size_kib: 64,
        skip_if_member_encrypted: true,
    };
    let pass = SecretString::new("group-master-key");
    let client = PoolClient::with_index(&pool, enc, Some(pass), vec![m1, m2], PoolIndex::open_in_memory().expect("mem"))
        .expect("client");

    let payload = b"secret multi-backend pooled payload!".repeat(20);
    let vpath = RemotePath::parse("/Docs/plan.txt").expect("path");
    let mut w = client
        .open_write_sized(&vpath, 0, true, None, Some(payload.len() as u64))
        .await
        .expect("open write")
        .expect("writer");
    w.write_all(&payload).await.expect("write");
    w.finish().await.expect("finish");

    // MostAvailable must pick BucketB (50 KB free > 10 KB free).
    assert!(b1.files.lock().expect("lock").is_empty());
    {
        let b2_files = b2.files.lock().expect("lock");
        assert_eq!(b2_files.len(), 1);
        let (remote_name, raw_bytes) = b2_files.iter().next().expect("entry");
        assert!(remote_name.ends_with(".gbe"));
        assert!(!remote_name.contains("plan.txt"));
        assert!(is_encrypted_prefix(raw_bytes));
    }

    // Download & decrypt cleanly via virtual path.
    let decrypted = client.read_chunk(&vpath, 0, payload.len() + 100).await.expect("read");
    assert_eq!(decrypted, payload);

    // Rename stays instant in virtual index.
    let renamed = RemotePath::parse("/Archive/plan-v2.txt").expect("renamed");
    client.rename(&vpath, &renamed).await.expect("rename");
    assert_eq!(client.stat(&renamed).await.expect("stat").size, Some(payload.len() as u64));
    assert!(client.stat(&vpath).await.is_err());

    // Wrong passphrase must fail decryption.
    let bad = PoolClient::with_index(
        &pool,
        PoolEncryptionSettings {
            mode: PoolEncryptionMode::ContentAndNames,
            chunk_size_kib: 64,
            skip_if_member_encrypted: true,
        },
        Some(SecretString::new("wrong-key")),
        vec![],
        PoolIndex::open_in_memory().expect("mem"),
    )
    .expect("bad client");
    assert!(bad.read_chunk(&renamed, 0, 100).await.is_err());
}

#[tokio::test]
async fn round_robin_and_manual_sync_work() {
    let (m1, b1) = make_member("m1", "Alpha", None, 1);
    let (m2, b2) = make_member("m2", "Beta", None, 2);
    let mut pool = StoragePool::new("p2", "RR Pool");
    pool.routing = RoutingPolicy::RoundRobin;
    let client = PoolClient::with_index(
        &pool,
        PoolEncryptionSettings::default(),
        None,
        vec![m1, m2],
        PoolIndex::open_in_memory().expect("mem"),
    )
    .expect("client");

    for name in ["/a.bin", "/b.bin"] {
        let p = RemotePath::parse(name).expect("path");
        let mut w = client.open_write_sized(&p, 0, true, None, Some(4)).await.expect("ow").expect("w");
        w.write_all(b"test").await.expect("wa");
        w.finish().await.expect("fin");
    }
    assert_eq!(b1.files.lock().expect("lock").len(), 1);
    assert_eq!(b2.files.lock().expect("lock").len(), 1);

    // Simulate external file uploaded directly into Alpha's pool folder.
    b1.files
        .lock()
        .expect("lock")
        .insert("/gravbay-pool/ext.txt".to_string(), b"hello".to_vec());
    let imported = client.sync_all_members().await.expect("sync");
    assert_eq!(imported, 1);
    let inbox = client.list(&RemotePath::parse("/Inbox/Alpha").expect("inbox")).await.expect("list");
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].name, "ext.txt");
}
