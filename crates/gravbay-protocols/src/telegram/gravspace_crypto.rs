//! Streaming `GVTG` v1 decryptor and `PBKDF2-HMAC-SHA256` / `tgk1` key unwrapping
//! compatible with `storage-object` (`gravspace`) with zero new crate dependencies.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use gravbay_core::{CoreError, CoreResult};
use sha2::{Digest, Sha256};

/// 4-byte magic prefix for `storage-object` Telegram encrypted part streams.
pub(super) const GVTG_MAGIC: &[u8; 4] = b"GVTG";
pub(super) const GVTG_VERSION: u8 = 1;
pub(super) const GVTG_HEADER_SIZE: usize = 48;
const NONCE_SIZE: usize = 12;
const TAG_SIZE: usize = 16;
const WRAP_PREFIX: &str = "tgk1";
const KEY_CHECK_CANARY: &[u8] = b"gravspace-tg-key-check-v1";

/// Return `true` when the leading bytes match the `GVTG` v1 header magic.
pub(super) fn is_gvtg_prefix(buf: &[u8]) -> bool {
    buf.len() >= GVTG_MAGIC.len() && &buf[..4] == GVTG_MAGIC
}

/// Decode a lowercase/uppercase hex string into raw bytes.
pub(super) fn decode_hex(s: &str) -> CoreResult<Vec<u8>> {
    let trimmed = s.trim();
    if !trimmed.len().is_multiple_of(2) {
        return Err(CoreError::Config {
            message: "Invalid hex length in Gravspace key metadata.".to_string(),
        });
    }
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16);
        let lo = (pair[1] as char).to_digit(16);
        match (hi, lo) {
            (Some(h), Some(l)) => out.push(((h << 4) | l) as u8),
            _ => {
                return Err(CoreError::Config {
                    message: "Invalid hex character in Gravspace key metadata.".to_string(),
                });
            }
        }
    }
    Ok(out)
}

/// Parse a canonical hyphenated UUID string into its 16-byte representation.
pub(super) fn parse_uuid_bytes(uid: &str) -> CoreResult<[u8; 16]> {
    let compact: String = uid.chars().filter(|&c| c != '-').collect();
    let raw = decode_hex(&compact)?;
    raw.as_slice().try_into().map_err(|_| CoreError::Config {
        message: "Invalid Gravspace file_uid UUID length.".to_string(),
    })
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_pad = [0_u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        k_pad[..32].copy_from_slice(&digest);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36_u8; 64];
    let mut opad = [0x5c_u8; 64];
    for i in 0..64 {
        ipad[i] ^= k_pad[i];
        opad[i] ^= k_pad[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

/// Derive a 32-byte KEK using PBKDF2-HMAC-SHA256 (matching `storage-object/src/crypto/envelope_key.rs`).
pub(super) fn pbkdf2_hmac_sha256(passphrase: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let iters = iterations.max(1);
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1_u32.to_be_bytes());
    let mut u = hmac_sha256(passphrase.as_bytes(), &block);
    let mut out = u;
    for _ in 1..iters {
        u = hmac_sha256(passphrase.as_bytes(), &u);
        for (o, b) in out.iter_mut().zip(u.iter()) {
            *o ^= *b;
        }
    }
    out
}

/// Unwrap a `tgk1:<nonce_hex>:<ct_hex>` payload using a 32-byte KEK.
pub(super) fn unwrap_tgk1(kek: &[u8; 32], payload: &str) -> CoreResult<Vec<u8>> {
    let mut parts = payload.split(':');
    let (Some(prefix), Some(n_hex), Some(c_hex), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(CoreError::AuthFailed {
            target: "Gravspace".to_string(),
            reason: "invalid wrapped DEK format".to_string(),
        });
    };
    if prefix != WRAP_PREFIX {
        return Err(CoreError::AuthFailed {
            target: "Gravspace".to_string(),
            reason: "unexpected wrapped DEK prefix".to_string(),
        });
    }
    let nonce = decode_hex(n_hex)?;
    let ct = decode_hex(c_hex)?;
    let nonce_arr: [u8; NONCE_SIZE] = nonce.as_slice().try_into().map_err(|_| {
        CoreError::AuthFailed {
            target: "Gravspace".to_string(),
            reason: "invalid wrapped DEK nonce length".to_string(),
        }
    })?;
    let cipher = Aes256Gcm::new_from_slice(kek).map_err(|e| CoreError::Config {
        message: format!("cipher init failed: {e}"),
    })?;
    cipher
        .decrypt(&Nonce::from(nonce_arr), ct.as_slice())
        .map_err(|_| CoreError::AuthFailed {
            target: "Gravspace".to_string(),
            reason: "wrong unlock passphrase or tampered wrapped DEK".to_string(),
        })
}

/// Verify that `kek` matches the `check_blob` stored in `telegram_keys`.
#[allow(dead_code)]
pub(super) fn verify_key_check_blob(kek: &[u8; 32], check_blob: &str) -> bool {
    unwrap_tgk1(kek, check_blob).is_ok_and(|p| p == KEY_CHECK_CANARY)
}

fn frame_nonce(base: &[u8; NONCE_SIZE], part_index: u16, frame_index: u32) -> [u8; NONCE_SIZE] {
    let mut out = *base;
    let p = part_index.to_be_bytes();
    let f = frame_index.to_be_bytes();
    out[0] ^= p[0];
    out[1] ^= p[1];
    out[2] ^= f[0];
    out[3] ^= f[1];
    out[4] ^= f[2];
    out[5] ^= f[3];
    out
}

fn frame_aad(file_uid: &[u8; 16], part_index: u16, frame_index: u32, is_final: bool) -> [u8; 23] {
    let mut aad = [0_u8; 23];
    aad[0..16].copy_from_slice(file_uid);
    aad[16..18].copy_from_slice(&part_index.to_be_bytes());
    aad[18..22].copy_from_slice(&frame_index.to_be_bytes());
    aad[22] = u8::from(is_final);
    aad
}

/// Incremental streaming decryptor for a single `GVTG` v1 Telegram part.
pub(super) struct GvtgDecryptState {
    cipher: Aes256Gcm,
    file_uid: [u8; 16],
    part_index: u16,
    base_nonce: [u8; NONCE_SIZE],
    frame_size: usize,
    frame_index: u32,
    raw: Vec<u8>,
    eof: bool,
    done: bool,
}

impl GvtgDecryptState {
    /// Initialize from the first chunk (at least `GVTG_HEADER_SIZE` bytes).
    pub(super) fn new(
        first_chunk: &[u8],
        dek: &[u8; 32],
        expected_uid: &[u8; 16],
        expected_part_index: u16,
    ) -> CoreResult<Self> {
        if first_chunk.len() < GVTG_HEADER_SIZE {
            return Err(CoreError::Connection {
                message: "truncated GVTG encrypted header".to_string(),
            });
        }
        if &first_chunk[0..4] != GVTG_MAGIC || first_chunk[4] != GVTG_VERSION {
            return Err(CoreError::Connection {
                message: "unsupported GVTG header version".to_string(),
            });
        }
        let part_index = u16::from_be_bytes([first_chunk[6], first_chunk[7]]);
        let mut file_uid = [0_u8; 16];
        file_uid.copy_from_slice(&first_chunk[16..32]);
        if &file_uid != expected_uid || part_index != expected_part_index {
            return Err(CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: "encrypted part identity or index mismatch".to_string(),
            });
        }
        let mut base_nonce = [0_u8; NONCE_SIZE];
        base_nonce.copy_from_slice(&first_chunk[32..44]);
        let frame_size =
            u32::from_be_bytes([first_chunk[44], first_chunk[45], first_chunk[46], first_chunk[47]])
                as usize;
        if frame_size == 0 || frame_size > 16 * 1024 * 1024 {
            return Err(CoreError::Connection {
                message: "invalid GVTG frame size".to_string(),
            });
        }
        let cipher = Aes256Gcm::new_from_slice(dek).map_err(|e| CoreError::Config {
            message: format!("cipher init failed: {e}"),
        })?;
        Ok(Self {
            cipher,
            file_uid,
            part_index,
            base_nonce,
            frame_size,
            frame_index: 0,
            raw: first_chunk[GVTG_HEADER_SIZE..].to_vec(),
            eof: false,
            done: false,
        })
    }

    pub(super) fn needs_raw(&self) -> bool {
        if self.done || self.eof {
            return false;
        }
        if self.raw.len() < 4 {
            return true;
        }
        let plain_len =
            u32::from_be_bytes([self.raw[0], self.raw[1], self.raw[2], self.raw[3]]) as usize;
        self.raw.len() < 4 + plain_len + TAG_SIZE
    }

    pub(super) fn push_raw(&mut self, bytes: &[u8]) {
        self.raw.extend_from_slice(bytes);
    }

    pub(super) fn mark_eof(&mut self) {
        self.eof = true;
    }

    pub(super) fn is_done(&self) -> bool {
        self.done
    }

    pub(super) fn next_plaintext(&mut self) -> CoreResult<Option<Vec<u8>>> {
        if self.done {
            return Ok(None);
        }
        if self.raw.len() < 4 {
            return Err(CoreError::Connection {
                message: "truncated GVTG ciphertext: missing final frame".to_string(),
            });
        }
        let plain_len =
            u32::from_be_bytes([self.raw[0], self.raw[1], self.raw[2], self.raw[3]]) as usize;
        if plain_len > self.frame_size {
            return Err(CoreError::Connection {
                message: "GVTG frame exceeds declared frame size".to_string(),
            });
        }
        let need = 4 + plain_len + TAG_SIZE;
        if self.raw.len() < need {
            return Err(CoreError::Connection {
                message: "truncated GVTG encrypted frame".to_string(),
            });
        }
        let ct: Vec<u8> = self.raw.drain(..need).skip(4).collect();
        let nonce = frame_nonce(&self.base_nonce, self.part_index, self.frame_index);
        let aad_mid = frame_aad(&self.file_uid, self.part_index, self.frame_index, false);
        let aad_final = frame_aad(&self.file_uid, self.part_index, self.frame_index, true);
        let (plain, is_final) = if let Ok(p) = self.cipher.decrypt(
            &Nonce::from(nonce),
            Payload { msg: &ct, aad: &aad_mid },
        ) {
            (p, false)
        } else if let Ok(p) = self.cipher.decrypt(
            &Nonce::from(nonce),
            Payload { msg: &ct, aad: &aad_final },
        ) {
            (p, true)
        } else {
            return Err(CoreError::AuthFailed {
                target: "Gravspace".to_string(),
                reason: "wrong unlock passphrase or corrupted GVTG frame".to_string(),
            });
        };
        self.frame_index = self.frame_index.wrapping_add(1);
        if is_final {
            if !self.raw.is_empty() {
                return Err(CoreError::Connection {
                    message: "unexpected trailing bytes after GVTG final frame".to_string(),
                });
            }
            self.done = true;
        }
        Ok(Some(plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt_test_part(
        dek: &[u8; 32],
        uid: &[u8; 16],
        part_index: u16,
        frame_size: usize,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut header = [0_u8; GVTG_HEADER_SIZE];
        header[0..4].copy_from_slice(GVTG_MAGIC);
        header[4] = GVTG_VERSION;
        header[6..8].copy_from_slice(&part_index.to_be_bytes());
        header[8..10].copy_from_slice(&1_u16.to_be_bytes());
        header[16..32].copy_from_slice(uid);
        let base_nonce = [7_u8; NONCE_SIZE];
        header[32..44].copy_from_slice(&base_nonce);
        header[44..48].copy_from_slice(&(frame_size as u32).to_be_bytes());
        let cipher = Aes256Gcm::new_from_slice(dek).unwrap();
        let mut out = header.to_vec();
        let chunks: Vec<&[u8]> = if payload.is_empty() {
            vec![&[]]
        } else {
            payload.chunks(frame_size).collect()
        };
        for (i, chunk) in chunks.iter().enumerate() {
            let is_final = i + 1 == chunks.len();
            let nonce = frame_nonce(&base_nonce, part_index, i as u32);
            let aad = frame_aad(uid, part_index, i as u32, is_final);
            let ct = cipher
                .encrypt(&Nonce::from(nonce), Payload { msg: chunk, aad: &aad })
                .unwrap();
            out.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
            out.extend_from_slice(&ct);
        }
        out
    }

    #[test]
    fn pbkdf2_tgk1_and_gvtg_streaming_roundtrip() {
        let kek = pbkdf2_hmac_sha256("correct-horse", b"salt-16-bytes-01", 100);
        let dek = [42_u8; 32];
        let cipher = Aes256Gcm::new_from_slice(&kek).unwrap();
        let n = [5_u8; NONCE_SIZE];
        let ct = cipher.encrypt(&Nonce::from(n), dek.as_slice()).unwrap();
        let to_hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let wrapped = format!("tgk1:{}:{}", to_hex(&n), to_hex(&ct));
        assert_eq!(unwrap_tgk1(&kek, &wrapped).unwrap(), dek);

        let uid = parse_uuid_bytes("550e8400-e29b-41d4-a716-446655440000").unwrap();
        let payload: Vec<u8> = (0..5000_usize).map(|i| (i % 251) as u8).collect();
        let enc = encrypt_test_part(&dek, &uid, 0, 1024, &payload);
        assert!(is_gvtg_prefix(&enc));

        let mut dec = GvtgDecryptState::new(&enc[..60], &dek, &uid, 0).unwrap();
        let mut recovered = Vec::new();
        let mut pos = 60;
        while !dec.is_done() {
            while dec.needs_raw() && pos < enc.len() {
                let end = (pos + 257).min(enc.len());
                dec.push_raw(&enc[pos..end]);
                pos = end;
            }
            if pos >= enc.len() {
                dec.mark_eof();
            }
            if let Some(chunk) = dec.next_plaintext().unwrap() {
                recovered.extend_from_slice(&chunk);
            }
        }
        assert_eq!(recovered, payload);
        let mut wrong = GvtgDecryptState::new(&enc, &[1_u8; 32], &uid, 0).unwrap();
        assert!(wrong.next_plaintext().is_err());
        assert!(GvtgDecryptState::new(&enc, &dek, &uid, 1).is_err());
    }
}
