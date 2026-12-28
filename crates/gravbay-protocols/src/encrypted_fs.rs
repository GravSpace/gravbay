//! Transparent single-backend `GBE1` encryption overlay for any `RemoteFs` (`N12`).

use std::sync::Arc;

use async_trait::async_trait;
use gravbay_core::{
    CoreError, CoreResult, FsCapabilities, MultipartResumeState, Permissions, RemoteEntry,
    RemoteFs, RemotePath, RemoteReader, RemoteWriter, SecretString, StorageQuota,
};

use crate::crypto::{
    decrypt_all_bytes, encrypt_bytes, is_encrypted_prefix, open_decrypt_state, DecryptState,
    StreamEncryptor, DEFAULT_CHUNK_SIZE, HEADER_LEN,
};

/// Wraps an existing `RemoteFs` to encrypt uploaded payloads and decrypt `GBE1` downloads.
pub struct EncryptedRemoteFs {
    inner: Arc<dyn RemoteFs>,
    passphrase: SecretString,
}

impl EncryptedRemoteFs {
    /// Wrap `inner` with client-side `GBE1` AES-256-GCM streaming encryption.
    #[must_use]
    pub fn new(inner: Arc<dyn RemoteFs>, passphrase: SecretString) -> Self {
        Self { inner, passphrase }
    }
}

struct EncWriter {
    inner: Box<dyn RemoteWriter>,
    enc: StreamEncryptor,
}

#[async_trait]
impl RemoteWriter for EncWriter {
    async fn write_all(&mut self, data: &[u8]) -> CoreResult<()> {
        let ct = self.enc.push(data)?;
        if !ct.is_empty() {
            self.inner.write_all(&ct).await?;
        }
        Ok(())
    }

    async fn finish(self: Box<Self>) -> CoreResult<()> {
        let mut inner = self.inner;
        let tail = self.enc.finish()?;
        if !tail.is_empty() {
            inner.write_all(&tail).await?;
        }
        inner.finish().await
    }

    async fn abort(self: Box<Self>) -> CoreResult<()> {
        self.inner.abort().await
    }
}

struct DecReader {
    inner: Box<dyn RemoteReader>,
    dec: DecryptState,
    buf: Vec<u8>,
    cursor: usize,
}

#[async_trait]
impl RemoteReader for DecReader {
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

struct PrefixReader {
    prefix: Vec<u8>,
    cursor: usize,
    inner: Box<dyn RemoteReader>,
}

#[async_trait]
impl RemoteReader for PrefixReader {
    async fn read_next(&mut self, max_len: usize) -> CoreResult<Vec<u8>> {
        if self.cursor < self.prefix.len() {
            let end = (self.cursor + max_len).min(self.prefix.len());
            let out = self.prefix[self.cursor..end].to_vec();
            self.cursor = end;
            return Ok(out);
        }
        self.inner.read_next(max_len).await
    }
}

#[async_trait]
impl RemoteFs for EncryptedRemoteFs {
    fn protocol_name(&self) -> &'static str {
        self.inner.protocol_name()
    }

    fn capabilities(&self) -> FsCapabilities {
        self.inner.capabilities()
    }

    async fn home_dir(&self) -> CoreResult<RemotePath> {
        self.inner.home_dir().await
    }

    async fn list(&self, path: &RemotePath) -> CoreResult<Vec<RemoteEntry>> {
        self.inner.list(path).await
    }

    async fn stat(&self, path: &RemotePath) -> CoreResult<RemoteEntry> {
        self.inner.stat(path).await
    }

    async fn mkdir(&self, path: &RemotePath) -> CoreResult<()> {
        self.inner.mkdir(path).await
    }

    async fn rename(&self, from: &RemotePath, to: &RemotePath) -> CoreResult<()> {
        self.inner.rename(from, to).await
    }

    async fn remove(&self, path: &RemotePath, recursive: bool) -> CoreResult<()> {
        self.inner.remove(path, recursive).await
    }

    async fn chmod(&self, path: &RemotePath, permissions: Permissions) -> CoreResult<()> {
        self.inner.chmod(path, permissions).await
    }

    async fn get_object_acl(&self, path: &RemotePath) -> CoreResult<Option<String>> {
        self.inner.get_object_acl(path).await
    }

    async fn set_object_acl(&self, path: &RemotePath, acl: &str) -> CoreResult<()> {
        self.inner.set_object_acl(path, acl).await
    }

    async fn presign_get(&self, path: &RemotePath, ttl_secs: u64) -> CoreResult<String> {
        self.inner.presign_get(path, ttl_secs).await
    }

    async fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<RemoteEntry>> {
        self.inner.search(query, limit).await
    }

    async fn storage_quota(&self) -> CoreResult<Option<StorageQuota>> {
        self.inner.storage_quota().await
    }

    fn is_connected(&self) -> bool {
        self.inner.is_connected()
    }

    async fn close(&self) -> CoreResult<()> {
        self.inner.close().await
    }

    async fn read_chunk(&self, path: &RemotePath, offset: u64, len: usize) -> CoreResult<Vec<u8>> {
        if offset == 0 {
            let raw = self.inner.read_chunk(path, 0, len.max(HEADER_LEN)).await?;
            if is_encrypted_prefix(&raw) {
                let full = self.inner.read_chunk(path, 0, usize::MAX / 2).await?;
                let plain = decrypt_all_bytes(&full, &self.passphrase)?;
                return Ok(plain.into_iter().take(len).collect());
            }
            return Ok(raw.into_iter().take(len).collect());
        }
        self.inner.read_chunk(path, offset, len).await
    }

    async fn write_chunk(&self, path: &RemotePath, offset: u64, data: &[u8]) -> CoreResult<()> {
        if offset != 0 {
            return Err(CoreError::Unsupported {
                operation: "random-offset encrypted write",
                protocol: self.protocol_name(),
            });
        }
        let ct = encrypt_bytes(data, &self.passphrase)?;
        self.inner.write_chunk(path, 0, &ct).await
    }

    async fn open_read(
        &self,
        path: &RemotePath,
        offset: u64,
    ) -> CoreResult<Option<Box<dyn RemoteReader>>> {
        let Some(mut inner) = self.inner.open_read(path, 0).await? else {
            return Ok(None);
        };
        let mut head = Vec::new();
        while head.len() < HEADER_LEN {
            let chunk = inner.read_next(HEADER_LEN - head.len()).await?;
            if chunk.is_empty() {
                break;
            }
            head.extend_from_slice(&chunk);
        }
        if !is_encrypted_prefix(&head) {
            // Plaintext legacy file: pass through transparently.
            if offset > 0 {
                if let Some(seeked) = self.inner.open_read(path, offset).await? {
                    return Ok(Some(seeked));
                }
            }
            return Ok(Some(Box::new(PrefixReader {
                prefix: head,
                cursor: 0,
                inner,
            })));
        }
        let (dec, _) = open_decrypt_state(&head, Some(&self.passphrase), offset, 1).await?;
        let inner = if offset == 0 {
            inner
        } else {
            let hdr = crate::crypto::EncryptionHeader::parse(&head).ok_or_else(|| {
                CoreError::Connection {
                    message: "invalid GBE1 header on encrypted object".to_string(),
                }
            })?;
            let ct_start = hdr.ciphertext_offset_for_chunk(offset / u64::from(hdr.chunk_size));
            self.inner
                .open_read(path, ct_start)
                .await?
                .unwrap_or(inner)
        };
        Ok(Some(Box::new(DecReader {
            inner,
            dec,
            buf: Vec::new(),
            cursor: 0,
        })))
    }

    async fn open_write(
        &self,
        path: &RemotePath,
        _offset: u64,
        truncate: bool,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let Some(inner) = self.inner.open_write(path, 0, truncate).await? else {
            return Ok(None);
        };
        let enc = StreamEncryptor::new_async(self.passphrase.clone(), DEFAULT_CHUNK_SIZE).await?;
        Ok(Some(Box::new(EncWriter { inner, enc })))
    }

    async fn open_write_sized(
        &self,
        path: &RemotePath,
        _offset: u64,
        truncate: bool,
        resume: Option<&MultipartResumeState>,
        total_size: Option<u64>,
    ) -> CoreResult<Option<Box<dyn RemoteWriter>>> {
        let enc_len = total_size.map(|n| crate::crypto::encrypted_size(n, DEFAULT_CHUNK_SIZE));
        let Some(inner) = self
            .inner
            .open_write_sized(path, 0, truncate, resume, enc_len)
            .await?
        else {
            return Ok(None);
        };
        let enc = StreamEncryptor::new_async(self.passphrase.clone(), DEFAULT_CHUNK_SIZE).await?;
        Ok(Some(Box::new(EncWriter { inner, enc })))
    }
}
