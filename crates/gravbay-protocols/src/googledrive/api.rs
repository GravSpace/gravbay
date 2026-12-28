//! Google Drive API v3 REST helpers (listing, folders, metadata, quota, resumable upload).

use chrono::{DateTime, Utc};
use gravbay_core::{CoreError, CoreResult, EntryKind, RemoteEntry, RemotePath, StorageQuota};
use serde::Deserialize;

pub(super) const DRIVE_FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
pub(super) const DRIVE_ABOUT_URL: &str = "https://www.googleapis.com/drive/v3/about";
pub(super) const DRIVE_UPLOAD_URL: &str =
    "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable";
pub(super) const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const FILE_FIELDS: &str = "id,name,mimeType,size,modifiedTime,parents";

#[derive(Debug, Clone, Deserialize)]
pub(super) struct DriveFile {
    pub(super) id: String,
    pub(super) name: String,
    #[serde(rename = "mimeType")]
    pub(super) mime_type: String,
    #[serde(default)]
    pub(super) size: Option<String>,
    #[serde(rename = "modifiedTime", default)]
    pub(super) modified_time: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FileListResponse {
    #[serde(default)]
    files: Vec<DriveFile>,
    #[serde(rename = "nextPageToken", default)]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AboutResponse {
    #[serde(rename = "storageQuota", default)]
    storage_quota: Option<AboutQuota>,
}

#[derive(Debug, Deserialize)]
struct AboutQuota {
    #[serde(default)]
    limit: Option<String>,
    #[serde(default)]
    usage: Option<String>,
}

impl DriveFile {
    pub(super) fn is_folder(&self) -> bool {
        self.mime_type == FOLDER_MIME
    }

    pub(super) fn into_entry(self, parent: &RemotePath) -> CoreResult<RemoteEntry> {
        let kind = if self.is_folder() {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        let size = self
            .size
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let modified = self
            .modified_time
            .as_deref()
            .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
            .map(|dt| dt.with_timezone(&Utc));
        let path = parent.join(&self.name)?;
        Ok(RemoteEntry {
            name: self.name,
            path,
            kind,
            size: Some(size),
            modified,
            permissions: None,
            owner: None,
        })
    }
}

/// Escape single quotes and backslashes for Google Drive query literals.
pub(super) fn escape_query(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\'', "\\'")
}

pub(super) fn parse_quota(body: &str) -> CoreResult<StorageQuota> {
    let parsed: AboutResponse = serde_json::from_str(body).map_err(|e| CoreError::Connection {
        message: format!("invalid Drive quota JSON: {e}"),
    })?;
    let q = parsed.storage_quota.unwrap_or(AboutQuota {
        limit: None,
        usage: None,
    });
    Ok(StorageQuota {
        used_bytes: q.usage.as_deref().and_then(|s| s.parse::<u64>().ok()),
        limit_bytes: q.limit.as_deref().and_then(|s| s.parse::<u64>().ok()),
    })
}

pub(super) fn map_http_err(op: &str, status: reqwest::StatusCode, body: &str) -> CoreError {
    if status == reqwest::StatusCode::NOT_FOUND {
        return CoreError::NotFound {
            path: op.to_string(),
        };
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return CoreError::AuthFailed {
            target: "Google Drive".to_string(),
            reason: format!("{op} returned HTTP {status}: {body}"),
        };
    }
    CoreError::Connection {
        message: format!("Google Drive {op} failed (HTTP {status}): {body}"),
    }
}

pub(super) async fn find_child(
    http: &reqwest::Client,
    token: &str,
    parent_id: &str,
    name: &str,
    folders_only: bool,
) -> CoreResult<Option<DriveFile>> {
    let mut q = format!(
        "'{}' in parents and name = '{}' and trashed = false",
        escape_query(parent_id),
        escape_query(name),
    );
    if folders_only {
        q.push_str(&format!(" and mimeType = '{FOLDER_MIME}'"));
    }
    let mut req = http
        .get(DRIVE_FILES_URL)
        .bearer_auth(token)
        .query(&[
            ("q", q.as_str()),
            ("fields", "files(id,name,mimeType,size,modifiedTime,parents)"),
            ("pageSize", "1"),
            ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"),
        ]);
    if folders_only {
        req = req.query(&[("orderBy", "createdTime")]);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Drive query failed: {e}"),
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_err("find", status, &text));
    }
    let list: FileListResponse =
        serde_json::from_str(&text).map_err(|e| CoreError::Connection {
            message: format!("invalid Drive list JSON: {e}"),
        })?;
    Ok(list.files.into_iter().next())
}

pub(super) async fn list_children(
    http: &reqwest::Client,
    token: &str,
    parent_id: &str,
) -> CoreResult<Vec<DriveFile>> {
    let q = format!("'{}' in parents and trashed = false", escape_query(parent_id));
    let fields = format!("nextPageToken,files({FILE_FIELDS})");
    let mut all = Vec::new();
    let mut page_token: Option<String> = None;

    loop {
        let mut req = http.get(DRIVE_FILES_URL).bearer_auth(token).query(&[
            ("q", q.as_str()),
            ("fields", fields.as_str()),
            ("pageSize", "200"),
            ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"),
        ]);
        if let Some(pt) = page_token.as_deref() {
            req = req.query(&[("pageToken", pt)]);
        }
        let resp = req.send().await.map_err(|e| CoreError::Connection {
            message: format!("Drive list failed: {e}"),
        })?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_http_err("list", status, &text));
        }
        let page: FileListResponse =
            serde_json::from_str(&text).map_err(|e| CoreError::Connection {
                message: format!("invalid Drive list JSON: {e}"),
            })?;
        all.extend(page.files);
        match page.next_page_token {
            Some(tok) if !tok.is_empty() => page_token = Some(tok),
            _ => break,
        }
    }
    Ok(all)
}

pub(super) async fn create_folder(
    http: &reqwest::Client,
    token: &str,
    parent_id: &str,
    name: &str,
) -> CoreResult<DriveFile> {
    let body = serde_json::json!({
        "name": name,
        "mimeType": FOLDER_MIME,
        "parents": [parent_id],
    });
    let resp = http
        .post(DRIVE_FILES_URL)
        .bearer_auth(token)
        .query(&[("fields", FILE_FIELDS)])
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Drive mkdir failed: {e}"),
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_err("mkdir", status, &text));
    }
    serde_json::from_str(&text).map_err(|e| CoreError::Connection {
        message: format!("invalid Drive mkdir JSON: {e}"),
    })
}

pub(super) async fn fetch_quota(http: &reqwest::Client, token: &str) -> CoreResult<StorageQuota> {
    let resp = http
        .get(DRIVE_ABOUT_URL)
        .bearer_auth(token)
        .query(&[("fields", "storageQuota")])
        .send()
        .await
        .map_err(|e| CoreError::Connection {
            message: format!("Drive quota fetch failed: {e}"),
        })?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_err("quota", status, &text));
    }
    parse_quota(&text)
}

pub(super) async fn init_resumable_upload(
    http: &reqwest::Client,
    token: &str,
    parent_id: &str,
    name: &str,
    existing_id: Option<&str>,
    total_size: Option<u64>,
) -> CoreResult<String> {
    let (url, method, meta) = match existing_id {
        Some(id) => (
            format!("https://www.googleapis.com/upload/drive/v3/files/{id}?uploadType=resumable"),
            reqwest::Method::PATCH,
            serde_json::json!({ "name": name }),
        ),
        None => (
            DRIVE_UPLOAD_URL.to_string(),
            reqwest::Method::POST,
            serde_json::json!({ "name": name, "parents": [parent_id] }),
        ),
    };
    let mut req = http
        .request(method, url)
        .bearer_auth(token)
        .header("X-Upload-Content-Type", "application/octet-stream")
        .header("Content-Type", "application/json; charset=UTF-8")
        .body(meta.to_string());
    if let Some(sz) = total_size {
        req = req.header("X-Upload-Content-Length", sz.to_string());
    }
    let resp = req.send().await.map_err(|e| CoreError::Connection {
        message: format!("Drive upload init failed: {e}"),
    })?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(map_http_err("upload init", status, &body));
    }
    resp.headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned)
        .ok_or_else(|| CoreError::Connection {
            message: "Google Drive resumable upload response missing Location header".to_string(),
        })
}
