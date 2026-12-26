//! Incremental `GBE1` decryption state for streaming & resumable Telegram downloads.

use gravbay_core::{CoreError, CoreResult, SecretString};

use super::crypto::{ChunkCipher, EncryptionHeader, HEADER_LEN};

/// Buffers raw ciphertext bytes from Telegram chunks and yields decrypted plaintext frames.
pub(super) struct DecryptState {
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
    pub(super) fn new(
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

    pub(super) fn is_done(&self) -> bool {
        self.done
    }

    /// Needs another raw Telegram chunk before the next frame's finality is known.
    pub(super) fn needs_raw(&self) -> bool {
        !self.done && !self.raw_eof && self.available() < self.frame_len + 1
    }

    pub(super) fn push_raw(&mut self, chunk: &[u8]) {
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

    pub(super) fn mark_eof(&mut self) {
        self.raw_eof = true;
    }

    fn available(&self) -> usize {
        self.raw_buf.len().saturating_sub(self.raw_cursor)
    }

    /// Decrypt and return the next plaintext chunk once enough raw bytes (or EOF) arrived.
    pub(super) fn next_plaintext(&mut self) -> CoreResult<Option<Vec<u8>>> {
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
pub(super) async fn open_decrypt_state(
    header_bytes: &[u8],
    passphrase: Option<&SecretString>,
    intra_skip: u64,
    download_chunk_size: u64,
) -> CoreResult<(DecryptState, Option<i32>)> {
    if header_bytes.len() < HEADER_LEN {
        return Err(CoreError::Connection {
            message: "encrypted Telegram Drive file header is truncated".to_string(),
        });
    }
    let header = EncryptionHeader::parse(header_bytes).ok_or_else(|| CoreError::Connection {
        message: "encrypted Telegram Drive file has an invalid GBE1 header".to_string(),
    })?;
    let pass = passphrase.cloned().ok_or_else(|| CoreError::AuthFailed {
        target: "Telegram Drive".to_string(),
        reason: "this file is encrypted; enable encryption in the bookmark settings and enter your passphrase".to_string(),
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
        let skip_chunks = (ct_offset / download_chunk_size) as i32;
        let raw_skip = (ct_offset % download_chunk_size) as usize;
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

#[cfg(test)]
mod tests {
    use super::super::crypto::{encrypt_file_blocking, EncryptionHeader, HEADER_LEN};
    use super::{open_decrypt_state, DecryptState};
    use gravbay_core::SecretString;
    use std::fs;

    #[tokio::test]
    async fn streaming_decrypt_handles_small_raw_chunks_and_resume_offset() {
        let pass = SecretString::new("stream-resume-pass");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let src = std::env::temp_dir().join(format!("gravbay-rc-src-{}-{nanos}", std::process::id()));
        let dst = std::env::temp_dir().join(format!("gravbay-rc-dst-{}-{nanos}", std::process::id()));
        let original: Vec<u8> = (0..1100_u32).map(|i| ((i * 37) % 256) as u8).collect();
        fs::write(&src, &original).expect("write src");
        encrypt_file_blocking(&src, &dst, &pass, 400).expect("encrypt");
        let blob = fs::read(&dst).expect("read blob");
        let _ = fs::remove_file(&src);
        let _ = fs::remove_file(&dst);

        // Full stream fed in tiny 137-byte fragments (mirrors arbitrary network chunking).
        let (mut dec, skip_opt) = open_decrypt_state(&blob[..HEADER_LEN], Some(&pass), 0, 512)
            .await
            .expect("open full");
        assert!(skip_opt.is_none());
        let mut out = Vec::new();
        for piece in blob[HEADER_LEN..].chunks(137) {
            dec.push_raw(piece);
            while let Some(chunk) = dec.next_plaintext().expect("decrypt chunk") {
                out.extend_from_slice(&chunk);
            }
        }
        dec.mark_eof();
        while let Some(chunk) = dec.next_plaintext().expect("decrypt final") {
            out.extend_from_slice(&chunk);
        }
        assert_eq!(out, original);

        // Resume at offset 550 (inside chunk 1, dropping 150 plaintext bytes).
        let header = EncryptionHeader::parse(&blob).expect("header");
        let (mut dec2, skip_opt2) =
            open_decrypt_state(&blob[..HEADER_LEN], Some(&pass), 550, 256)
                .await
                .expect("open resume");
        let skip_chunks = skip_opt2.expect("resume seeks past chunk 0");
        let start = (skip_chunks as usize) * 256;
        assert!(start <= header.ciphertext_offset_for_chunk(1) as usize);
        let mut resumed = Vec::new();
        for piece in blob[start..].chunks(111) {
            dec2.push_raw(piece);
            while let Some(chunk) = dec2.next_plaintext().expect("decrypt resumed") {
                resumed.extend_from_slice(&chunk);
            }
        }
        dec2.mark_eof();
        while let Some(chunk) = dec2.next_plaintext().expect("decrypt resumed final") {
            resumed.extend_from_slice(&chunk);
        }
        assert_eq!(resumed, &original[550..]);
        let _: fn(&DecryptState) -> bool = DecryptState::is_done;
    }
}
