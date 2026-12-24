//! Secret-free TOML persistence for paused/unfinished transfer jobs.

use std::fs;
use std::path::{Path, PathBuf};

use gravbay_core::{AppConfig, CoreError, CoreResult, MultipartResumeState, RemotePath};
use serde::{Deserialize, Serialize};

use crate::job::{Direction, TransferId, TransferJob, TransferState};

#[derive(Debug, Default, Serialize, Deserialize)]
struct TransferStoreFile {
    #[serde(default)]
    jobs: Vec<PersistedTransfer>,
}

/// Serializable snapshot of one unfinished transfer (contains zero credentials).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedTransfer {
    /// Original transfer job identifier.
    pub id: u64,
    /// Optional bookmark ID associated with the transfer.
    pub bookmark_id: Option<String>,
    /// Upload or download direction.
    pub direction: Direction,
    /// Local filesystem path.
    pub local_path: PathBuf,
    /// Normalized remote path string.
    pub remote_path: String,
    /// Total file size in bytes.
    pub total_bytes: u64,
    /// Bytes transferred before pause/exit (resume offset).
    pub transferred_bytes: u64,
    /// Persisted state (restored `Running`/`Queued` entries become `Paused`).
    pub state: TransferState,
    /// Optional S3 multipart upload resume state (backward-compatible default `None`).
    #[serde(default)]
    pub multipart_resume: Option<MultipartResumeState>,
}

/// Loads and stores unfinished transfer queue entries on disk as TOML.
pub struct TransferStateStore;

impl TransferStateStore {
    /// Default path under the platform config directory (`transfers.toml`).
    pub fn default_path() -> CoreResult<PathBuf> {
        Ok(AppConfig::config_dir()?.join("transfers.toml"))
    }

    /// Load persisted jobs from `path`. Missing files return an empty list.
    pub fn load_from(path: &Path) -> CoreResult<Vec<TransferJob>> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(path).map_err(|err| CoreError::Config {
            message: format!("failed to read {}: {err}", path.display()),
        })?;
        let parsed: TransferStoreFile = toml::from_str(&raw).map_err(|err| CoreError::Config {
            message: format!("failed to parse {}: {err}", path.display()),
        })?;
        let mut jobs = Vec::new();
        for item in parsed.jobs {
            let Ok(remote_path) = RemotePath::parse(&item.remote_path) else {
                continue;
            };
            let state = match item.state {
                TransferState::Running | TransferState::Queued => TransferState::Paused,
                other => other,
            };
            jobs.push(TransferJob {
                id: TransferId(item.id),
                bookmark_id: item.bookmark_id,
                direction: item.direction,
                local_path: item.local_path,
                remote_path,
                total_bytes: item.total_bytes,
                transferred_bytes: item.transferred_bytes,
                bytes_per_sec: 0,
                state,
                attempts: 0,
                multipart_resume: item.multipart_resume,
            });
        }
        Ok(jobs)
    }

    /// Save unfinished jobs to `path` as pretty TOML.
    pub fn save_to(path: &Path, jobs: &[TransferJob]) -> CoreResult<()> {
        let persisted = TransferStoreFile {
            jobs: jobs
                .iter()
                .filter(|j| j.is_unfinished())
                .map(|j| PersistedTransfer {
                    id: j.id.0,
                    bookmark_id: j.bookmark_id.clone(),
                    direction: j.direction,
                    local_path: j.local_path.clone(),
                    remote_path: j.remote_path.to_string(),
                    total_bytes: j.total_bytes,
                    transferred_bytes: j.transferred_bytes,
                    state: j.state.clone(),
                    multipart_resume: j.multipart_resume.clone(),
                })
                .collect(),
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Config {
                message: format!("failed to create {}: {err}", parent.display()),
            })?;
        }
        let encoded = toml::to_string_pretty(&persisted).map_err(|err| CoreError::Config {
            message: format!("failed to encode transfer state: {err}"),
        })?;
        fs::write(path, encoded).map_err(|err| CoreError::Config {
            message: format!("failed to write {}: {err}", path.display()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gravbay_core::RemotePath;

    use super::TransferStateStore;
    use crate::job::{Direction, TransferId, TransferJob, TransferState};

    #[test]
    fn roundtrips_unfinished_jobs_as_paused() {
        let dir =
            std::env::temp_dir().join(format!("gravbay-transfer-test-{}", std::process::id()));
        let path = dir.join("transfers.toml");
        let jobs = vec![
            TransferJob {
                id: TransferId(7),
                bookmark_id: Some("prod".into()),
                direction: Direction::Upload,
                local_path: PathBuf::from("/tmp/app.zip"),
                remote_path: RemotePath::parse("/srv/app.zip").expect("valid path"),
                total_bytes: 5000,
                transferred_bytes: 1200,
                bytes_per_sec: 512,
                state: TransferState::Running,
                attempts: 1,
                multipart_resume: None,
            },
            TransferJob {
                id: TransferId(8),
                bookmark_id: Some("prod".into()),
                direction: Direction::Download,
                local_path: PathBuf::from("/tmp/done.txt"),
                remote_path: RemotePath::parse("/srv/done.txt").expect("valid path"),
                total_bytes: 100,
                transferred_bytes: 100,
                bytes_per_sec: 0,
                state: TransferState::Completed,
                attempts: 0,
                multipart_resume: None,
            },
        ];

        TransferStateStore::save_to(&path, &jobs).expect("save");
        let loaded = TransferStateStore::load_from(&path).expect("load");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, TransferId(7));
        assert_eq!(loaded[0].transferred_bytes, 1200);
        assert_eq!(loaded[0].state, TransferState::Paused);
    }
}
