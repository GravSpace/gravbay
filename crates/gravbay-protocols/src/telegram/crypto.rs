//! Streaming AES-256-GCM payload encryption (`GBE1`) for Telegram Drive.
//!
//! Each uploaded Telegram document part is self-describing:
//! - 36-byte header: magic `GBE1`, version `0x01`, 3 reserved bytes,
//!   16-byte random Argon2id salt, 7-byte random nonce prefix,
//!   u32 LE chunk size (default 1 MiB), 1 reserved flags byte.
//! - Consecutive AES-256-GCM frames with nonce `prefix(7) || idx_be(4) || is_last(1)`
//!   and AAD `b"GBE1" || idx_be(4) || is_last(1)` to prevent reordering and truncation.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use aes_gcm::{AeadInOut, Aes256Gcm, KeyInit};
use argon2::Argon2;
use gravbay_core::{CoreError, CoreResult, SecretString};
use zeroize::Zeroizing;

pub(super) const MAGIC: &[u8; 4] = b"GBE1";
const VERSION: u8 = 0x01;
pub(super) const HEADER_LEN: usize = 36;
pub(super) const TAG_LEN: usize = 16;
pub(super) const DEFAULT_CHUNK_SIZE: u32 = 1024 * 1024;
const SALT_LEN: usize = 16;
const NONCE_PREFIX_LEN: usize = 7;

/// Parsed `GBE1` encryption header preceding the first encrypted chunk of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct EncryptionHeader {
    pub(super) salt: [u8; SALT_LEN],
    pub(super) nonce_prefix: [u8; NONCE_PREFIX_LEN],
    pub(super) chunk_size: u32,
}

impl EncryptionHeader {
    pub(super) fn generate(chunk_size: u32) -> CoreResult<Self> {
        let mut salt = [0_u8; SALT_LEN];
        let mut nonce_prefix = [0_u8; NONCE_PREFIX_LEN];
        getrandom::fill(&mut salt).map_err(|e| CoreError::Connection {
            message: format!("failed to generate encryption salt: {e}"),
        })?;
        getrandom::fill(&mut nonce_prefix).map_err(|e| CoreError::Connection {
            message: format!("failed to generate encryption nonce: {e}"),
        })?;
        Ok(Self {
            salt,
            nonce_prefix,
            chunk_size,
        })
    }

    pub(super) fn to_bytes(self) -> [u8; HEADER_LEN] {
        let mut out = [0_u8; HEADER_LEN];
        out[0..4].copy_from_slice(MAGIC);
        out[4] = VERSION;
        out[8..24].copy_from_slice(&self.salt);
        out[24..31].copy_from_slice(&self.nonce_prefix);
        out[31..35].copy_from_slice(&self.chunk_size.to_le_bytes());
        out
    }

    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC || bytes[4] != VERSION {
            return None;
        }
        let mut salt = [0_u8; SALT_LEN];
        let mut nonce_prefix = [0_u8; NONCE_PREFIX_LEN];
        salt.copy_from_slice(&bytes[8..24]);
        nonce_prefix.copy_from_slice(&bytes[24..31]);
        let chunk_size = u32::from_le_bytes([bytes[31], bytes[32], bytes[33], bytes[34]]);
        if chunk_size == 0 || chunk_size > 16 * 1024 * 1024 {
            return None;
        }
        Some(Self {
            salt,
            nonce_prefix,
            chunk_size,
        })
    }

    /// Byte offset inside the Telegram document where plaintext chunk `chunk_idx` starts.
    pub(super) fn ciphertext_offset_for_chunk(&self, chunk_idx: u64) -> u64 {
        let frame_len = u64::from(self.chunk_size) + TAG_LEN as u64;
        (HEADER_LEN as u64).saturating_add(chunk_idx.saturating_mul(frame_len))
    }

    /// Expected ciphertext frame length (including tag) for a full non-final chunk.
    pub(super) fn full_frame_len(&self) -> usize {
        self.chunk_size as usize + TAG_LEN
    }
}

/// Returns `true` when `prefix` starts with the `GBE1` v1 magic header.
pub(super) fn is_encrypted_prefix(prefix: &[u8]) -> bool {
    prefix.len() >= 5 && &prefix[0..4] == MAGIC && prefix[4] == VERSION
}

/// Stateful AES-256-GCM chunk cipher bound to a single `EncryptionHeader`.
pub(super) struct ChunkCipher {
    cipher: Aes256Gcm,
    nonce_prefix: [u8; NONCE_PREFIX_LEN],
}

impl ChunkCipher {
    pub(super) fn from_passphrase(
        passphrase: &SecretString,
        header: &EncryptionHeader,
    ) -> CoreResult<Self> {
        let mut key = Zeroizing::new([0_u8; 32]);
        Argon2::default()
            .hash_password_into(passphrase.expose_secret().as_bytes(), &header.salt, &mut *key)
            .map_err(|e| CoreError::Connection {
                message: format!("failed to derive encryption key: {e}"),
            })?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|e| CoreError::Connection {
            message: format!("failed to initialize AES-256-GCM cipher: {e}"),
        })?;
        Ok(Self {
            cipher,
            nonce_prefix: header.nonce_prefix,
        })
    }

    fn nonce_and_aad(&self, chunk_idx: u32, is_last: bool) -> ([u8; 12], [u8; 9]) {
        let idx = chunk_idx.to_be_bytes();
        let last = u8::from(is_last);
        let mut nonce = [0_u8; 12];
        nonce[0..7].copy_from_slice(&self.nonce_prefix);
        nonce[7..11].copy_from_slice(&idx);
        nonce[11] = last;
        let mut aad = [0_u8; 9];
        aad[0..4].copy_from_slice(MAGIC);
        aad[4..8].copy_from_slice(&idx);
        aad[8] = last;
        (nonce, aad)
    }

    pub(super) fn encrypt_chunk(
        &self,
        chunk_idx: u32,
        is_last: bool,
        buf: &mut Vec<u8>,
    ) -> CoreResult<()> {
        let (nonce, aad) = self.nonce_and_aad(chunk_idx, is_last);
        self.cipher
            .encrypt_in_place(&nonce.into(), &aad, buf)
            .map_err(|_| CoreError::Connection {
                message: "failed to encrypt Telegram Drive chunk".to_string(),
            })
    }

    pub(super) fn decrypt_chunk(
        &self,
        chunk_idx: u32,
        is_last: bool,
        buf: &mut Vec<u8>,
    ) -> CoreResult<()> {
        let (nonce, aad) = self.nonce_and_aad(chunk_idx, is_last);
        self.cipher
            .decrypt_in_place(&nonce.into(), &aad, buf)
            .map_err(|_| CoreError::AuthFailed {
                target: "Telegram Drive".to_string(),
                reason: "decryption failed (wrong passphrase or corrupted file)".to_string(),
            })
    }
}

/// Encrypt a zero-byte file into a standalone `GBE1` blob (header + empty authenticated frame).
pub(super) fn encrypt_empty(passphrase: &SecretString) -> CoreResult<Vec<u8>> {
    let header = EncryptionHeader::generate(DEFAULT_CHUNK_SIZE)?;
    let cipher = ChunkCipher::from_passphrase(passphrase, &header)?;
    let mut out = Vec::with_capacity(HEADER_LEN + TAG_LEN);
    out.extend_from_slice(&header.to_bytes());
    let mut frame = Vec::with_capacity(TAG_LEN);
    cipher.encrypt_chunk(0, true, &mut frame)?;
    out.extend_from_slice(&frame);
    Ok(out)
}

/// Encrypt `src_path` into `dst_path` using chunked AES-256-GCM; returns ciphertext byte length.
pub(super) fn encrypt_file_blocking(
    src_path: &Path,
    dst_path: &Path,
    passphrase: &SecretString,
    chunk_size: u32,
) -> CoreResult<u64> {
    let header = EncryptionHeader::generate(chunk_size)?;
    let cipher = ChunkCipher::from_passphrase(passphrase, &header)?;
    let mut src = File::open(src_path)?;
    let plain_len = src.metadata()?.len();
    let mut dst = File::create(dst_path)?;
    dst.write_all(&header.to_bytes())?;
    let mut written = HEADER_LEN as u64;

    if plain_len == 0 {
        let mut frame = Vec::with_capacity(TAG_LEN);
        cipher.encrypt_chunk(0, true, &mut frame)?;
        dst.write_all(&frame)?;
        written += frame.len() as u64;
        dst.flush()?;
        return Ok(written);
    }

    let cap = chunk_size as usize;
    let mut buf = Vec::with_capacity(cap + TAG_LEN);
    let mut remaining = plain_len;
    let mut idx = 0_u32;
    while remaining > 0 {
        let take = remaining.min(cap as u64) as usize;
        buf.resize(take, 0);
        src.read_exact(&mut buf)?;
        remaining -= take as u64;
        let is_last = remaining == 0;
        cipher.encrypt_chunk(idx, is_last, &mut buf)?;
        dst.write_all(&buf)?;
        written += buf.len() as u64;
        idx = idx.checked_add(1).ok_or_else(|| CoreError::Connection {
            message: "encrypted file exceeds maximum chunk index".to_string(),
        })?;
    }
    dst.flush()?;
    Ok(written)
}

/// Encrypt an in-memory buffer into a standalone `GBE1` blob.
pub(super) fn encrypt_bytes(data: &[u8], passphrase: &SecretString) -> CoreResult<Vec<u8>> {
    let header = EncryptionHeader::generate(DEFAULT_CHUNK_SIZE)?;
    let cipher = ChunkCipher::from_passphrase(passphrase, &header)?;
    let cap = DEFAULT_CHUNK_SIZE as usize;
    let mut out = Vec::with_capacity(HEADER_LEN + data.len() + TAG_LEN);
    out.extend_from_slice(&header.to_bytes());
    if data.is_empty() {
        let mut frame = Vec::with_capacity(TAG_LEN);
        cipher.encrypt_chunk(0, true, &mut frame)?;
        out.extend_from_slice(&frame);
        return Ok(out);
    }
    let mut pos = 0_usize;
    let mut idx = 0_u32;
    while pos < data.len() {
        let end = (pos + cap).min(data.len());
        let is_last = end == data.len();
        let mut frame = data[pos..end].to_vec();
        cipher.encrypt_chunk(idx, is_last, &mut frame)?;
        out.extend_from_slice(&frame);
        pos = end;
        idx = idx.checked_add(1).ok_or_else(|| CoreError::Connection {
            message: "encrypted payload exceeds maximum chunk index".to_string(),
        })?;
    }
    Ok(out)
}

/// Decrypt an entire `GBE1` buffer.
pub(super) fn decrypt_all_bytes(data: &[u8], passphrase: &SecretString) -> CoreResult<Vec<u8>> {
    let header = EncryptionHeader::parse(data).ok_or_else(|| CoreError::Connection {
        message: "invalid GBE1 header".to_string(),
    })?;
    let cipher = ChunkCipher::from_passphrase(passphrase, &header)?;
    let body = &data[HEADER_LEN..];
    let frame_len = header.full_frame_len();
    let mut out = Vec::new();
    let mut pos = 0_usize;
    let mut idx = 0_u32;
    loop {
        let rem = body.len().saturating_sub(pos);
        let (take, is_last) = if rem > frame_len {
            (frame_len, false)
        } else {
            (rem, true)
        };
        let mut frame = body[pos..pos + take].to_vec();
        cipher.decrypt_chunk(idx, is_last, &mut frame)?;
        out.extend_from_slice(&frame);
        pos += take;
        if is_last {
            break;
        }
        idx += 1;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "crypto_tests.rs"]
mod tests;
