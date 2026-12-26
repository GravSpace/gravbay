//! Unit tests for Telegram Drive `GBE1` streaming encryption.

use std::fs;
use std::path::PathBuf;

use gravbay_core::SecretString;

use super::{
    decrypt_all_bytes, encrypt_empty, encrypt_file_blocking, is_encrypted_prefix,
    EncryptionHeader, HEADER_LEN, TAG_LEN,
};

fn tmp_path(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("gravbay-crypto-{label}-{}-{nanos}", std::process::id()))
}

#[test]
fn empty_file_roundtrips_and_has_valid_header() {
    let pass = SecretString::new("correct horse battery staple");
    let blob = encrypt_empty(&pass).expect("encrypt empty");
    assert_eq!(blob.len(), HEADER_LEN + TAG_LEN);
    assert!(is_encrypted_prefix(&blob));
    let plain = decrypt_all_bytes(&blob, &pass).expect("decrypt empty");
    assert!(plain.is_empty());
}

#[test]
fn multipart_chunk_boundaries_roundtrip() {
    let pass = SecretString::new("test-passphrase-123");
    let src = tmp_path("src");
    let dst = tmp_path("dst");
    let original: Vec<u8> = (0..1500_u32).map(|i| (i % 251) as u8).collect();
    fs::write(&src, &original).expect("write src");

    let ct_len = encrypt_file_blocking(&src, &dst, &pass, 500).expect("encrypt");
    let blob = fs::read(&dst).expect("read encrypted");
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&dst);

    assert_eq!(ct_len as usize, blob.len());
    assert_eq!(blob.len(), HEADER_LEN + 1500 + 3 * TAG_LEN);
    let plain = decrypt_all_bytes(&blob, &pass).expect("decrypt");
    assert_eq!(plain, original);
}

#[test]
fn wrong_passphrase_and_tampering_fail() {
    let pass = SecretString::new("right-pass");
    let wrong = SecretString::new("wrong-pass");
    let src = tmp_path("tamper-src");
    let dst = tmp_path("tamper-dst");
    let original = b"sensitive telegram drive payload".repeat(40);
    fs::write(&src, &original).expect("write src");

    encrypt_file_blocking(&src, &dst, &pass, 256).expect("encrypt");
    let mut blob = fs::read(&dst).expect("read encrypted");
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&dst);

    assert!(decrypt_all_bytes(&blob, &wrong).is_err());

    let last = blob.len() - 1;
    blob[last] ^= 0xAA;
    assert!(decrypt_all_bytes(&blob, &pass).is_err());
}

#[test]
fn truncated_final_chunk_is_rejected() {
    let pass = SecretString::new("truncate-pass");
    let src = tmp_path("trunc-src");
    let dst = tmp_path("trunc-dst");
    fs::write(&src, vec![7_u8; 512]).expect("write src");

    encrypt_file_blocking(&src, &dst, &pass, 256).expect("encrypt");
    let mut blob = fs::read(&dst).expect("read encrypted");
    let _ = fs::remove_file(&src);
    let _ = fs::remove_file(&dst);

    // Drop the second chunk completely; chunk 0 has is_last=false so tag check must fail.
    blob.truncate(HEADER_LEN + 256 + TAG_LEN);
    assert!(decrypt_all_bytes(&blob, &pass).is_err());
}

#[test]
fn legacy_plaintext_is_not_detected_as_encrypted() {
    assert!(!is_encrypted_prefix(b"hello world"));
    assert!(!is_encrypted_prefix(b"GBE1\x02rest"));
    assert!(EncryptionHeader::parse(b"plain text").is_none());
}
