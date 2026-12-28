//! `RemoteFs` implementation for `PoolClient` (streaming `GBE1` encryption + virtual index).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use gravbay_core::{
    CoreError, CoreResult, FsCapabilities, MultipartResumeState, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString, StorageQuota,
};

use crate::crypto::{encrypted_size, open_decrypt_state, DecryptState, StreamEncryptor, HEADER_LEN};

use super::index::{PoolFileRecord, PoolIndex};
use super::router::select_member;
use super::PoolClient;

fn random_hex_id() -> CoreResult<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| CoreError::Connection {
        message: format!("failed to generate object id: {e}"),
    })?;
    let mut out = [0_u8; 32];
    for (i, b) in bytes.into_iter().enumerate() {
        out[i * 2] = HEX[(b >> 4) as usize];
        out[i * 2 + 1] = HEX[(b & 0x0f) as usize];
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn build_remote_path(root_prefix: &str, vpath: &RemotePath, hide_name: bool) -> CoreResult<RemotePath> {
    let base = RemotePath::parse(if root_prefix.trim().is_empty() {
        "/gravbay-pool"
    } else {
        root_prefix.trim()
    })?;
    if hide_name {
        let name = format!("{}.gbe", random_hex_id()?);
        base.join(&name)
    } else {
        let rel = vpath.as_str().trim_start_matches('/');
        base.join(rel)
    }
}

struct EncryptedPoolWriter {
    inner: Box<dyn RemoteWriter>,
    encryptor: Option<StreamEncryptor>,
    index: Arc<Mutex<PoolIndex>>,
    record: PoolFileRecord,
    plain_written: u64,
}

#[async_trait]
impl RemoteWriter for EncryptedPoolWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        self.plain_written = self.plain_written.saturating_add(data.len() as u64);
        if let Some(enc) = self.encryptor.as_mut() {
            let ct = enc.push(data)?;
            if !ct.is_empty() {
                self.inner.write_all(&ct).await?;
            }
            Ok(())
        } else {
            self.inner.write_all(data).await
        }
    }

    async fn finish(mut self: Box<Self>) -> CoreResult<()> {
        if let Some(enc) = self.encryptor.take() {
            let tail = enc.finish()?;
            if !tail.is_empty() {
                self.inner.write_all(&tail).await?;
            }
        }
        self.inner.finish().await?;
        let mut rec = self.record;
        rec.size = self.plain_written;
        rec.modified_unix = Some(Utc::now().timestamp());
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .upsert_file(&rec)
    }

    async fn abort(self: Box<Self>) -> CoreResult<()> {
        self.inner.abort().await
    }
}

struct EncryptedPoolReader {
    inner: Box<dyn RemoteReader>,
    dec: DecryptState,
    buf: Vec<u8>,
    cursor: usize,
}

#[async_trait]
impl RemoteReader for EncryptedPoolReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        loop {
            if self.cursor < self.buf.len() {
                if self.cursor == 0 && self.buf.len() <= max_len {
                    return Ok(std::mem::take(&mut self.buf));
                }
                let end = (self.cursor + max_len).min(self.buf.len());
                let out = self.buf[self.cursor..end].to_vec();
                self.cursor = end;
                if self.cursor >= self.buf.len() {
                    self.buf.clear();
                    self.cursor = 0;
                }
                return Ok(out);
            }
            if let Some(plain) = self.dec.next_plaintext()? {
                if !plain.is_empty() {
                    self.buf = plain;
                    self.cursor = 0;
                }
                continue;
            }
            if self.dec.is_done() {
                return Ok(Vec::new());
            }
            let raw = self.inner.read_next(256 * 1024).await?;
            if raw.is_empty() {
                self.dec.mark_eof();
            } else {
                self.dec.push_raw(&raw);
            }
        }
    }
}

#[async_trait]
impl RemoteFs for PoolClient {
    fn protocol_name(&self) -> &'static str {
        "Storage Pool"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: false,
            supports_resume_upload: false,
            supports_rename: true,
            supports_write: self.members.iter().any(|m| m.config.enabled && m.fs.capabilities().supports_write),
        }
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        Ok(RemotePath::root())
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .list(path)
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .stat(path)
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .mkdir(path)
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .rename(from, to)
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        let victims = self
            .index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .remove(path, recursive)?;
        for rec in victims {
            if let Some(member) = self.member_by_id(&rec.member_id) {
                if let Ok(rpath) = RemotePath::parse(&rec.remote_path) {
                    let _ = member.fs.remove(&rpath, false).await;
                }
            }
        }
        Ok(())
    }

    async fn chmod(&self, _path: &RemotePath, _permissions: Permissions) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "chmod",
            protocol: "Storage Pool",
        })
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        let Some(mut reader) = self.open_read(path, offset).await? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        while out.len() < len {
            let need = len - out.len();
            let piece = reader.read_next(need).await?;
            if piece.is_empty() {
                break;
            }
            out.extend_from_slice(&piece);
        }
        Ok(out)
    }

    async fn write_chunk(&self, _path: &RemotePath, _offset: u64, _data: &[u8]) -> CoreResult<()> {
        Err(CoreError::Unsupported {
            operation: "random write",
            protocol: "Storage Pool",
        })
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let rec = self
            .index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .get_file(path)?
            .ok_or_else(|| CoreError::NotFound {
                path: path.as_str().to_string(),
            })?;
        let member = self
            .member_by_id(&rec.member_id)
            .ok_or_else(|| CoreError::Connection {
                message: format!("pool member '{}' is not connected", rec.member_id),
            })?;
        let rpath = RemotePath::parse(&rec.remote_path)?;
        if !rec.encrypted {
            return member.fs.open_read(&rpath, offset).await;
        }
        let header_bytes = member.fs.read_chunk(&rpath, 0, HEADER_LEN).await?;
        let (dec, _) =
            open_decrypt_state(&header_bytes, self.passphrase.as_ref(), offset, 1).await?;
        let ct_start = if offset == 0 {
            HEADER_LEN as u64
        } else {
            let hdr = crate::crypto::EncryptionHeader::parse(&header_bytes).ok_or_else(|| {
                CoreError::Connection {
                    message: "invalid GBE1 header on pool object".to_string(),
                }
            })?;
            hdr.ciphertext_offset_for_chunk(offset / u64::from(hdr.chunk_size))
        };
        let Some(inner) = member.fs.open_read(&rpath, ct_start).await? else {
            return Err(CoreError::Unsupported {
                operation: "stream read",
                protocol: member.fs.protocol_name(),
            });
        };
        Ok(Some(Box::new(EncryptedPoolReader {
            inner,
            dec,
            buf: Vec::new(),
            cursor: 0,
        })))
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        _offset: u64,
        _truncate: bool,
        _resume: Option<&MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let (pick_idx, next_cursor) = {
            let idx = self.index.lock().map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?;
            let usage = idx.member_usage_map()?;
            let rr = idx.get_rr_cursor();
            let chosen = select_member(
                self.routing,
                &self.members,
                &usage,
                total_size.unwrap_or(0),
                rr,
            )
            .ok_or_else(|| CoreError::Connection {
                message: "no eligible storage pool member has enough space or write permission"
                    .to_string(),
            })?;
            let _ = idx.set_rr_cursor(chosen.1);
            chosen
        };
        let _ = next_cursor;
        let member = &self.members[pick_idx];
        let encrypt = self.should_encrypt_for(member);
        let hide_name = encrypt && self.encryption.mode.hides_filenames();
        let remote_path = build_remote_path(&member.config.root_prefix, path, hide_name)?;
        if let Some(parent) = remote_path.parent() {
            let _ = ensure_remote_dirs(&member.fs, &parent).await;
        }
        let chunk_bytes = self.encryption.chunk_size_bytes();
        let expected_wire_size = total_size.map(|sz| {
            if encrypt {
                encrypted_size(sz, chunk_bytes)
            } else {
                sz
            }
        });
        let inner = member
            .fs
            .open_write_sized(&remote_path, 0, true, None, expected_wire_size)
            .await?
            .ok_or_else(|| CoreError::Unsupported {
                operation: "stream write",
                protocol: member.fs.protocol_name(),
            })?;
        let encryptor = if encrypt {
            let pass: SecretString =
                self.passphrase
                    .clone()
                    .ok_or_else(|| CoreError::AuthFailed {
                        target: "Storage Pool".to_string(),
                        reason: "pool group encryption passphrase missing".to_string(),
                    })?;
            Some(StreamEncryptor::new_async(pass, chunk_bytes).await?)
        } else {
            None
        };
        Ok(Some(Box::new(EncryptedPoolWriter {
            inner,
            encryptor,
            index: Arc::clone(&self.index),
            record: PoolFileRecord {
                path: path.as_str().to_string(),
                size: total_size.unwrap_or(0),
                modified_unix: None,
                member_id: member.config.bookmark_id.clone(),
                remote_path: remote_path.as_str().to_string(),
                encrypted: encrypt,
            },
            plain_written: 0,
        })))
    }

    async fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<RemoteEntry>> {
        self.index
            .lock()
            .map_err(|_| CoreError::Connection {
                message: "pool index lock poisoned".to_string(),
            })?
            .search_files(query, limit)
    }

    async fn storage_quota(&self) -> CoreResult<Option<StorageQuota>> {
        let sum = self.quota_summary().await?;
        Ok(Some(StorageQuota {
            used_bytes: Some(sum.total_used_bytes),
            limit_bytes: sum.total_limit_bytes,
        }))
    }

    async fn close(&self) -> CoreResult<()> {
        for m in &self.members {
            let _ = m.fs.close().await;
        }
        Ok(())
    }
}

async fn ensure_remote_dirs(fs: &Arc<dyn RemoteFs>, target: &RemotePath) -> CoreResult<()> {
    let raw = target.as_str();
    if raw == "/" {
        return Ok(());
    }
    let mut built = String::new();
    for seg in raw.trim_start_matches('/').split('/').filter(|s| !s.is_empty()) {
        built.push('/');
        built.push_str(seg);
        if let Ok(rp) = RemotePath::parse(&built) {
            let _ = fs.mkdir(&rp).await;
        }
    }
    Ok(())
}
