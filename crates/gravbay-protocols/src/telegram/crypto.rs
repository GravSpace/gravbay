//! Re-export shared `GBE1` encryption helpers for Telegram Drive.

pub(super) use crate::crypto::{
    decrypt_all_bytes, encrypt_bytes, encrypt_empty, encrypt_file_blocking, is_encrypted_prefix,
    DEFAULT_CHUNK_SIZE, HEADER_LEN,
};
