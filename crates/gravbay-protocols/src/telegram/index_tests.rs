//! Unit tests for `DriveIndex`, `/Inbox` direct upload deduplication, and 10k-file listing.

use gravbay_core::RemotePath;

use super::caption::{format_caption_message, CaptionMeta};
use super::index::{is_manifest_filename, DriveFileMeta, DriveIndex, DrivePart, INBOX_DIR};

#[test]
fn mkdir_upsert_list_rename_and_remove_work() {
    let mut idx = DriveIndex::default();
    let docs = RemotePath::parse("/Docs").unwrap_or_else(|_| RemotePath::root());
    idx.mkdir(&docs);
    let file = docs
        .join("notes.txt")
        .unwrap_or_else(|_| RemotePath::root());
    idx.upsert_file(
        &file,
        DriveFileMeta {
            size: 42,
            modified_unix: Some(1_700_000_000),
            parts: vec![DrivePart {
                index: 0,
                message_id: 10,
                size: 42,
            }],
            unmanaged: false,
            sender_id: None,
        },
    );
    let listed = idx.list(&docs).unwrap_or_default();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "notes.txt");

    let renamed = RemotePath::parse("/Archive").unwrap_or_else(|_| RemotePath::root());
    assert!(idx.rename(&docs, &renamed).is_ok());
    assert_eq!(idx.list(&renamed).unwrap_or_default().len(), 1);

    let ids = idx.remove(&renamed, true).unwrap_or_default();
    assert_eq!(ids, vec![10]);
    assert!(idx.list(&RemotePath::root()).unwrap_or_default().is_empty());
}

#[test]
fn caption_roundtrip_and_multipart_rebuild() {
    let c0 = format_caption_message(&CaptionMeta {
        path: "/Videos/movie.mkv".to_string(),
        size: 5_000,
        part: 0,
        parts: 2,
        part_size: 3_000,
    })
    .text;
    let c1 = r#"gravbay:v1 {"path":"/Videos/movie.mkv","size":5000,"part":1,"parts":2,"part_size":2000}"#.to_string();
    let idx = DriveIndex::rebuild_from_captions(&[(102, c1), (101, c0)]);
    let meta = idx.files.get("/Videos/movie.mkv");
    assert!(meta.is_some());
    if let Some(m) = meta {
        assert_eq!(m.size, 5_000);
        assert_eq!(m.parts.len(), 2);
        assert_eq!(m.parts[0].message_id, 101);
        assert_eq!(m.parts[1].message_id, 102);
    }
}

#[test]
fn inbox_deduplicates_collisions_and_skips_manifest_names() {
    assert!(is_manifest_filename("gravbay_index.json"));
    assert!(is_manifest_filename("gravbay_index.json.gz"));
    assert!(!is_manifest_filename("report.pdf"));

    let mut idx = DriveIndex::default();
    assert!(idx.upsert_unmanaged_file(10, "report.pdf", 100, Some(1_700_000_010), Some(7)));
    assert!(!idx.upsert_unmanaged_file(10, "report.pdf", 100, Some(1_700_000_010), Some(7)));
    assert!(idx.upsert_unmanaged_file(11, "report.pdf", 200, Some(1_700_000_011), Some(8)));

    let inbox = RemotePath::parse(INBOX_DIR).unwrap_or_else(|_| RemotePath::root());
    let entries = idx.list(&inbox).unwrap_or_default();
    assert_eq!(entries.len(), 2);
    assert!(idx.files.contains_key("/Inbox/report.pdf"));
    assert!(idx.files.contains_key("/Inbox/report-11.pdf"));
}

#[test]
fn ten_thousand_files_list_uses_parent_index() {
    let mut idx = DriveIndex::default();
    for i in 0..10_000_i32 {
        let dir = format!("/d{}", i % 200);
        if let Ok(path) = RemotePath::parse(&format!("{dir}/file_{i}.bin")) {
            idx.upsert_file(
                &path,
                DriveFileMeta {
                    size: u64::try_from(i).unwrap_or(0),
                    modified_unix: None,
                    parts: vec![DrivePart {
                        index: 0,
                        message_id: i + 1,
                        size: 10,
                    }],
                    unmanaged: false,
                    sender_id: None,
                },
            );
        }
    }
    let sample = RemotePath::parse("/d7").unwrap_or_else(|_| RemotePath::root());
    assert_eq!(idx.list(&sample).unwrap_or_default().len(), 50);
    assert_eq!(idx.list(&RemotePath::root()).unwrap_or_default().len(), 200);
}
