//! Shared `GBE1` streaming AES-256-GCM encryption module used by Telegram Drive and Storage Pools.

mod gbe1;
mod stream;

pub(crate) use gbe1::{
    decrypt_all_bytes, encrypt_bytes, encrypt_empty, encrypt_file_blocking, is_encrypted_prefix,
    EncryptionHeader, DEFAULT_CHUNK_SIZE, HEADER_LEN, TAG_LEN,
};
pub(crate) use stream::{open_decrypt_state, DecryptState, StreamEncryptor};

/// Compute the exact ciphertext byte length produced by `GBE1` for a plaintext of `plain_len` bytes.
#[must_use]
pub(crate) fn encrypted_size(plain_len: u64, chunk_size: u32) -> u64 {
    let cs = u64::from(chunk_size.max(1));
    let frames = if plain_len == 0 {
        1
    } else {
        plain_len.div_ceil(cs)
    };
    (HEADER_LEN as u64)
        .saturating_add(plain_len)
        .saturating_add(frames.saturating_mul(TAG_LEN as u64))
}

#[cfg(test)]
mod tests;
