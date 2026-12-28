//! Automatic post-transfer SHA-256 verification (`V4`, capped at 500 MiB).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::Context;
use gravbay_core::{RemoteFs, RemotePath};
use gravbay_transfer::{QueueSnapshot, TransferId, TransferState};

use crate::app::GravbayApp;
use crate::app_info_modal::{local_sha256, stream_sha256};
use crate::state::Toast;

/// Upper size cap for automatic post-transfer SHA-256 verification (matches Settings UI).
pub(crate) const AUTO_VERIFY_MAX_BYTES: u64 = 500 * 1024 * 1024;

/// Decide whether a completed transfer should trigger automatic streaming SHA-256 verification.
pub(crate) fn should_auto_verify(enabled: bool, size: u64) -> bool {
    enabled && size > 0 && size <= AUTO_VERIFY_MAX_BYTES
}

/// Inspect a queue snapshot and spawn streaming verification for newly completed eligible jobs.
pub(crate) fn check_and_spawn_verify(
    app: &mut GravbayApp,
    snap: &QueueSnapshot,
    verified_ids: &mut HashSet<TransferId>,
    cx: &mut Context<GravbayApp>,
) {
    if snap.jobs.is_empty() {
        verified_ids.clear();
        return;
    }
    if !app.bookmarks.config.verify_sha256 {
        return;
    }
    let Some(fs) = app.tabs.active().fs.clone() else {
        return;
    };
    let to_verify: Vec<(String, RemotePath, PathBuf)> = snap
        .jobs
        .iter()
        .filter(|j| j.state == TransferState::Completed && should_auto_verify(true, j.total_bytes))
        .filter(|j| verified_ids.insert(j.id))
        .map(|j| {
            let name = j.remote_path.file_name().to_string();
            (name, j.remote_path.clone(), j.local_path.clone())
        })
        .collect();

    for (name, remote, local) in to_verify {
        spawn_verify_pair(app, Arc::clone(&fs), name, remote, local, cx);
    }
}

fn spawn_verify_pair(
    app: &GravbayApp,
    fs: Arc<dyn RemoteFs>,
    name: String,
    remote: RemotePath,
    local: PathBuf,
    cx: &mut Context<GravbayApp>,
) {
    let rt = app.runtime.handle().clone();
    cx.spawn(async move |this, cx| {
        if !local.is_file() {
            return;
        }
        let remote_res = rt
            .spawn(async move { stream_sha256(fs, &remote).await })
            .await;
        let local_res = rt.spawn_blocking(move || local_sha256(&local)).await;
        let _ = this.update(cx, |app, cx| {
            match (remote_res, local_res) {
                (Ok(Ok(r_hex)), Ok(Ok(l_hex))) if r_hex.eq_ignore_ascii_case(&l_hex) => {
                    app.show_toast(Toast::success(format!("SHA-256 verified: {name}")));
                }
                (Ok(Ok(_)), Ok(Ok(_))) => {
                    app.show_toast(Toast::error(format!("SHA-256 MISMATCH: {name}")));
                }
                _ => {
                    app.show_toast(Toast::info(format!("SHA-256 check skipped for {name}")));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_auto_verify_size_cap() {
        assert!(!should_auto_verify(false, 1024));
        assert!(!should_auto_verify(true, 0));
        assert!(should_auto_verify(true, 1024));
        assert!(should_auto_verify(true, AUTO_VERIFY_MAX_BYTES));
        assert!(!should_auto_verify(true, AUTO_VERIFY_MAX_BYTES + 1));
    }
}
