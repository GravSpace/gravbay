//! Live Docker integration tests for SFTP, FTP, and S3 (MinIO).
//!
//! Run with:
//! `docker compose -f docker/docker-compose.yml --profile m4 up -d`
//! `cargo test -p gravbay-protocols --test docker_protocols -- --ignored`

use std::sync::Arc;

use gravbay_core::{AuthMethod, Bookmark, HostKeyStore, ProtocolKind, RemotePath, SecretString};
use gravbay_protocols::connect;
use tokio::sync::Mutex;

const TEST_PASS: &str = "gravbay-test-password";

#[cfg(feature = "ftp")]
#[tokio::test]
#[ignore = "requires docker compose --profile m4 (vsftpd on 127.0.0.1:2121)"]
async fn ftp_roundtrip_and_resume_chunk() {
    let mut bm = Bookmark::new(
        "ftp-docker",
        "Docker FTP",
        ProtocolKind::Ftp,
        "127.0.0.1",
        "gravbay",
        AuthMethod::Password,
    );
    bm.port = 2121;
    let secret = SecretString::new(TEST_PASS);
    let host_keys = Arc::new(Mutex::new(HostKeyStore::default()));
    let fs = connect(&bm, Some(&secret), host_keys)
        .await
        .expect("ftp connect");

    let home = fs.home_dir().await.expect("home_dir");
    let dir = home.join("gravbay-it-ftp").expect("dir path");
    let _ = fs.remove(&dir, true).await;
    fs.mkdir(&dir).await.expect("mkdir");

    let file = dir.join("hello.bin").expect("file path");
    let payload = b"gravbay-ftp-roundtrip-payload";
    fs.write_chunk(&file, 0, payload).await.expect("write");
    let tail = fs.read_chunk(&file, 8, 12).await.expect("ranged read");
    assert_eq!(&tail, &payload[8..20]);

    let renamed = dir.join("moved.bin").expect("moved path");
    fs.rename(&file, &renamed).await.expect("rename");
    let entries = fs.list(&dir).await.expect("list");
    assert!(entries.iter().any(|e| e.name == "moved.bin"));

    fs.remove(&dir, true).await.expect("cleanup");
    let _ = fs.close().await;
}

#[cfg(feature = "s3")]
#[tokio::test]
#[ignore = "requires docker compose --profile m4 (minio on 127.0.0.1:9000 with bucket 'gravbay-test')"]
async fn s3_minio_roundtrip_and_multipart() {
    let mut bm = Bookmark::new(
        "s3-docker",
        "Docker MinIO",
        ProtocolKind::S3,
        "127.0.0.1",
        "gravbay",
        AuthMethod::S3AccessKey {
            access_key_id: "gravbay".to_string(),
        },
    );
    bm.port = 9000;
    bm.bucket = Some("gravbay-test".to_string());
    bm.region = Some("us-east-1".to_string());
    bm.endpoint = Some("http://127.0.0.1:9000".to_string());
    bm.force_path_style = true;
    bm.use_tls = Some(false);

    let secret = SecretString::new(TEST_PASS);
    let host_keys = Arc::new(Mutex::new(HostKeyStore::default()));
    let fs = connect(&bm, Some(&secret), host_keys)
        .await
        .expect("s3 connect");

    let dir = RemotePath::parse("/gravbay-it-s3").expect("dir");
    let _ = fs.remove(&dir, true).await;
    fs.mkdir(&dir).await.expect("mkdir");

    let file = dir.join("sample.txt").expect("file");
    let payload = b"gravbay-s3-minio-integration-payload";
    let mut writer = fs
        .open_write(&file, 0, true)
        .await
        .expect("open_write")
        .expect("S3Writer");
    writer.write_all(payload).await.expect("write_all");
    writer.finish().await.expect("finish");

    let chunk = fs.read_chunk(&file, 8, 8).await.expect("ranged get");
    assert_eq!(&chunk, &payload[8..16]);

    let moved = dir.join("renamed.txt").expect("moved");
    fs.rename(&file, &moved).await.expect("rename");
    let list = fs.list(&dir).await.expect("list");
    assert!(list.iter().any(|e| e.name == "renamed.txt"));

    fs.remove(&dir, true).await.expect("cleanup");
    let _ = fs.close().await;
}
