//! Incremental `GBE1` encryptor/decryptor state for streaming uploads and resumable downloads.

use gravbay_core::{CoreError, CoreResult, SecretString};

use super::gbe1::{ChunkCipher, EncryptionHeader, HEADER_LEN, TAG_LEN};

/// Buffers raw plaintext bytes and emits `GBE1` header + authenticated ciphertext frames.
pub(crate) struct StreamEncryptor {
    cipher: ChunkCipher,
    header: EncryptionHeader,
    header_emitted: bool,
    plain_buf: Vec<u8>,
    next_chunk_idx: u32,
}

impl StreamEncryptor {
    /// Initialize a new encryptor on a blocking thread so Argon2id does not stall Tokio workers.
    pub(crate) async fn new_async(
        passphrase: SecretString,
        chunk_size: u32,
    ) -> CoreResult<Self> {
        let header = EncryptionHeader::generate(chunk_size.max(1024))?;
        let cipher =
            tokio::task::spawn_blocking(move || ChunkCipher::from_passphrase(&passphrase, &header))
                .await
                .map_err(|e| CoreError::Connection {
                    message: format!("key derivation task failed: {e}"),
                })??;
        Ok(Self {
            cipher,
            header,
            header_emitted: false,
            plain_buf: Vec::with_capacity(header.chunk_size as usize),
            next_chunk_idx: 0,
        })
    }

    /// Feed plaintext and return ready ciphertext bytes (non-final full frames only).
    ///
    /// Keeps at least 1 byte buffered when exact-aligned so finality (`is_last`) is always accurate.
    pub(crate) fn push(&mut self, data: &[u8]) -> CoreResult<Vec<u8>> {
        let mut out = Vec::new();
        if !self.header_emitted {
            out.extend_from_slice(&self.header.to_bytes());
            self.header_emitted = true;
        }
        self.plain_buf.extend_from_slice(data);
        let cap = self.header.chunk_size as usize;
        while self.plain_buf.len() > cap {
            let mut frame: Vec<u8> = self.plain_buf.drain(..cap).collect();
            frame.reserve(TAG_LEN);
            let idx = self.next_chunk_idx;
            self.next_chunk_idx = idx.checked_add(1).ok_or_else(|| CoreError::Connection {
                message: "encrypted stream exceeds maximum chunk index".to_string(),
            })?;
            self.cipher.encrypt_chunk(idx, false, &mut frame)?;
            out.extend_from_slice(&frame);
        }
        Ok(out)
    }

    /// Flush remaining buffered plaintext (or an empty authenticated frame) with `is_last = true`.
    pub(crate) fn finish(mut self) -> CoreResult<Vec<u8>> {
        let mut out = Vec::new();
        if !self.header_emitted {
            out.extend_from_slice(&self.header.to_bytes());
        }
        let cap = self.header.chunk_size as usize;
        while self.plain_buf.len() > cap {
            let mut frame: Vec<u8> = self.plain_buf.drain(..cap).collect();
            let idx = self.next_chunk_idx;
            self.next_chunk_idx = idx.checked_add(1).ok_or_else(|| CoreError::Connection {
                message: "encrypted stream exceeds maximum chunk index".to_string(),
            })?;
            self.cipher.encrypt_chunk(idx, false, &mut frame)?;
            out.extend_from_slice(&frame);
        }
        let mut last = self.plain_buf;
        last.reserve(TAG_LEN);
        self.cipher
            .encrypt_chunk(self.next_chunk_idx, true, &mut last)?;
        out.extend_from_slice(&last);
        Ok(out)
    }
}

/// Buffers raw ciphertext bytes from network chunks and yields decrypted plaintext frames.
pub(crate) struct DecryptState {
    cipher: ChunkCipher,
    frame_len: usize,
    raw_buf: Vec<u8>,
    raw_cursor: usize,
    raw_skip: usize,
    raw_eof: bool,
    next_chunk_idx: u32,
    drop_plain: usize,
    done: bool,
}

impl DecryptState {
    pub(crate) fn new(
        cipher: ChunkCipher,
        header: &EncryptionHeader,
        initial_raw: Vec<u8>,
        raw_skip: usize,
        next_chunk_idx: u32,
        drop_plain: usize,
    ) -> Self {
        Self {
            cipher,
            frame_len: header.full_frame_len(),
            raw_buf: initial_raw,
            raw_cursor: 0,
            raw_skip,
            raw_eof: false,
            next_chunk_idx,
            drop_plain,
            done: false,
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        self.done
    }

    /// Needs another raw chunk before the next frame's finality is known.
    pub(crate) fn needs_raw(&self) -> bool {
        !self.done && !self.raw_eof && self.available() < self.frame_len + 1
    }

    pub(crate) fn push_raw(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        if self.raw_skip > 0 {
            let skip = self.raw_skip.min(chunk.len());
            self.raw_skip -= skip;
            if skip >= chunk.len() {
                return;
            }
            self.raw_buf.extend_from_slice(&chunk[skip..]);
        } else {
            self.raw_buf.extend_from_slice(chunk);
        }
    }

    pub(crate) fn mark_eof(&mut self) {
        self.raw_eof = true;
    }

    fn available(&self) -> usize {
        self.raw_buf.len().saturating_sub(self.raw_cursor)
    }

    /// Decrypt and return the next plaintext chunk once enough raw bytes (or EOF) arrived.
    pub(crate) fn next_plaintext(&mut self) -> CoreResult<Option<Vec<u8>>> {
        if self.done || self.needs_raw() {
            return Ok(None);
        }
        let avail = self.available();
        let (take, is_last) = if avail > self.frame_len {
            (self.frame_len, false)
        } else {
            (avail, true)
        };
        let end = self.raw_cursor + take;
        let mut frame = self.raw_buf[self.raw_cursor..end].to_vec();
        self.raw_cursor = end;
        if self.raw_cursor >= self.raw_buf.len() {
            self.raw_buf.clear();
            self.raw_cursor = 0;
        } else if self.raw_cursor >= self.frame_len {
            self.raw_buf.drain(..self.raw_cursor);
            self.raw_cursor = 0;
        }

        let idx = self.next_chunk_idx;
        self.next_chunk_idx = self.next_chunk_idx.saturating_add(1);
        self.cipher.decrypt_chunk(idx, is_last, &mut frame)?;
        if is_last {
            self.done = true;
        }
        if self.drop_plain > 0 {
            let drop_n = self.drop_plain.min(frame.len());
            self.drop_plain -= drop_n;
            frame.drain(..drop_n);
        }
        Ok(Some(frame))
    }
}

/// Derive a `ChunkCipher` on a blocking thread so Argon2id does not stall Tokio workers.
pub(crate) async fn open_decrypt_state(
    header_bytes: &[u8],
    passphrase: Option<&SecretString>,
    intra_skip: u64,
    download_chunk_size: u64,
) -> CoreResult<(DecryptState, Option<i32>)> {
    if header_bytes.len() < HEADER_LEN {
        return Err(CoreError::Connection {
            message: "encrypted file header is truncated".to_string(),
        });
    }
    let header = EncryptionHeader::parse(header_bytes).ok_or_else(|| CoreError::Connection {
        message: "encrypted file has an invalid GBE1 header".to_string(),
    })?;
    let pass = passphrase.cloned().ok_or_else(|| CoreError::AuthFailed {
        target: "Encrypted Storage".to_string(),
        reason: "this file is encrypted; configure your encryption passphrase to open it"
            .to_string(),
    })?;
    let cipher = tokio::task::spawn_blocking(move || ChunkCipher::from_passphrase(&pass, &header))
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("key derivation task failed: {e}"),
        })??;

    let chunk_size = u64::from(header.chunk_size);
    let target_chunk = intra_skip / chunk_size;
    let drop_plain = (intra_skip % chunk_size) as usize;
    let next_chunk_idx = u32::try_from(target_chunk).map_err(|_| CoreError::Connection {
        message: "resume offset exceeds maximum encrypted chunk index".to_string(),
    })?;

    if target_chunk == 0 {
        let initial_raw = header_bytes[HEADER_LEN..].to_vec();
        Ok((
            DecryptState::new(cipher, &header, initial_raw, 0, 0, drop_plain),
            None,
        ))
    } else {
        let ct_offset = header.ciphertext_offset_for_chunk(target_chunk);
        let skip_chunks = (ct_offset / download_chunk_size.max(1)) as i32;
        let raw_skip = (ct_offset % download_chunk_size.max(1)) as usize;
        Ok((
            DecryptState::new(
                cipher,
                &header,
                Vec::new(),
                raw_skip,
                next_chunk_idx,
                drop_plain,
            ),
            Some(skip_chunks),
        ))
    }
}
