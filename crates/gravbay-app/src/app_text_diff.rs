//! Local-vs-remote unified text diff viewer action (`V5`).

use std::sync::Arc;

use gpui_kit::{Context, PathPromptOptions};
use gravbay_core::{CoreResult, RemoteFs, RemotePath};

use crate::app::GravbayApp;
use crate::preview_format_extra::format_unified_diff;
use crate::state::preview::{content_hash, PreviewContent, PreviewState, MAX_TEXT_PREVIEW_BYTES};
use crate::state::{ActiveModal, Toast};

const DIFF_CHUNK_BYTES: usize = 128 * 1024;

impl GravbayApp {
    /// Prompt for a local UTF-8 text file and display a unified diff against the active Info modal file.
    pub(crate) fn compare_info_text_diff(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = (match self.modal.as_ref() {
            Some(ActiveModal::Info(d)) if !d.entry.is_dir() => Some(d.entry.clone()),
            _ => None,
        }) else {
            return;
        };
        if entry.size.is_some_and(|s| s > MAX_TEXT_PREVIEW_BYTES) {
            self.show_toast(Toast::info("Text diff is limited to files ≤ 2 MiB"));
            cx.notify();
            return;
        }
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select local text file to diff".into()),
        });
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(local_path) = paths.into_iter().next() else {
                return;
            };
            let local_label = local_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "local".to_string());
            let remote_path = entry.path.clone();
            let remote_label = format!("remote/{}", entry.name);
            let local_read = rt
                .spawn_blocking(move || read_local_utf8(&local_path))
                .await
                .unwrap_or_else(|e| Err(format!("read failed: {e}")));
            let remote_read = rt
                .spawn(async move { read_remote_utf8(fs, &remote_path).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                let (local_text, remote_text) = match (local_read, remote_read) {
                    (Ok(l), Ok(Ok(r))) => (l, r),
                    (Err(e), _) => {
                        app.show_toast(Toast::error(e));
                        cx.notify();
                        return;
                    }
                    (_, Ok(Err(e))) => {
                        app.show_toast(Toast::error(e.to_string()));
                        cx.notify();
                        return;
                    }
                    (_, Err(e)) => {
                        app.show_toast(Toast::error(format!("diff task failed: {e}")));
                        cx.notify();
                        return;
                    }
                };
                let diff = format_unified_diff(&local_label, &local_text, &remote_label, &remote_text);
                let baseline_hash = content_hash(&diff);
                app.modal = None;
                app.clear_preview_temp();
                app.preview_editor = None;
                app.preview_editor_sub = None;
                app.preview_dirty_stale = false;
                app.preview_seq = app.preview_seq.wrapping_add(1);
                let mut pv = PreviewState::loading(entry, app.preview_seq);
                pv.content = PreviewContent::Text {
                    language: "diff",
                    baseline_hash,
                    editable: false,
                };
                app.preview = Some(pv);
                app.pending_editor_text = Some((diff, "diff"));
                cx.notify();
            });
        })
        .detach();
    }
}

fn read_local_utf8(path: &std::path::Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("stat failed: {e}"))?;
    if meta.len() > MAX_TEXT_PREVIEW_BYTES {
        return Err("Local file exceeds 2 MiB text diff limit".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("read failed: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "Local file is not valid UTF-8 text".to_string())
}

async fn read_remote_utf8(fs: Arc<dyn RemoteFs>, path: &RemotePath) -> CoreResult<String> {
    let mut buf = Vec::new();
    let max = MAX_TEXT_PREVIEW_BYTES as usize;
    if let Some(mut reader) = fs.open_read(path, 0).await? {
        while buf.len() <= max {
            let chunk = reader.read_next(DIFF_CHUNK_BYTES).await?;
            if chunk.is_empty() {
                break;
            }
            buf.extend_from_slice(&chunk);
        }
    } else {
        let mut offset = 0u64;
        while buf.len() <= max {
            let chunk = fs.read_chunk(path, offset, DIFF_CHUNK_BYTES).await?;
            if chunk.is_empty() {
                break;
            }
            offset = offset.saturating_add(chunk.len() as u64);
            buf.extend_from_slice(&chunk);
        }
    }
    if buf.len() > max {
        return Err(gravbay_core::CoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Remote file exceeds 2 MiB text diff limit",
        )));
    }
    String::from_utf8(buf).map_err(|_| {
        gravbay_core::CoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Remote file is not valid UTF-8 text",
        ))
    })
}
