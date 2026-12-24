//! Controller helpers for the Get Info modal (on-demand SHA-256 & S3 presigned URL).

use std::sync::Arc;

use gpui_kit::{AnyElement, ClipboardItem, Context, IntoElement};
use gravbay_core::{CoreResult, RemoteEntry, RemoteFs, RemotePath};
use sha2::{Digest, Sha256};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::components::info_modal::{render_info_modal, InfoModalCallbacks};
use crate::state::modal::InfoDraft;
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

const HASH_CHUNK_BYTES: usize = 256 * 1024;

impl GravbayApp {
    pub(crate) fn open_info_modal(&mut self, entry: RemoteEntry) {
        self.modal = Some(ActiveModal::Info(InfoDraft::new(entry)));
    }

    pub(crate) fn render_info_modal_view(
        &self,
        p: Palette,
        draft: &InfoDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_edit_perms = self.tabs.active().fs.as_ref().is_some_and(|fs| {
            let c = fs.capabilities();
            c.supports_chmod || c.supports_object_acl
        });
        let supports_presign = self
            .tabs
            .active()
            .fs
            .as_ref()
            .is_some_and(|fs| fs.protocol_name() == "S3");
        let path_str = draft.entry.path.to_string();
        let entry_for_chmod = draft.entry.clone();
        let on_chmod = can_edit_perms.then(|| {
            on_view(cx, move |this, w, cx| {
                this.open_chmod_modal(entry_for_chmod.clone(), w, cx);
            })
        });
        let sha_copy = draft.sha256.clone();
        let url_copy = draft.presigned_url.clone();

        render_info_modal(
            p,
            draft,
            supports_presign,
            self.bookmarks.config.reduce_motion,
            InfoModalCallbacks {
                on_copy_path: on_view(cx, move |this, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(path_str.clone()));
                    this.show_toast(Toast::success(format!("Copied {path_str}")));
                    cx.notify();
                }),
                on_compute_sha256: on_view(cx, |this, _, cx| {
                    this.compute_info_sha256(cx);
                }),
                on_copy_sha256: on_view(cx, move |this, _, cx| {
                    if let Some(hex) = sha_copy.clone() {
                        cx.write_to_clipboard(ClipboardItem::new_string(hex));
                        this.show_toast(Toast::success("SHA-256 copied"));
                        cx.notify();
                    }
                }),
                on_select_presign_ttl: on_view_arg(cx, |this, ttl: u64, _, cx| {
                    if let Some(ActiveModal::Info(d)) = this.modal.as_mut() {
                        d.presign_ttl_secs = ttl;
                        d.presigned_url = None;
                        d.presign_error = None;
                        cx.notify();
                    }
                }),
                on_generate_presign: on_view(cx, |this, _, cx| {
                    this.generate_info_presign(cx);
                }),
                on_copy_presign: on_view(cx, move |this, _, cx| {
                    if let Some(url) = url_copy.clone() {
                        cx.write_to_clipboard(ClipboardItem::new_string(url));
                        this.show_toast(Toast::success("Presigned URL copied"));
                        cx.notify();
                    }
                }),
                on_chmod,
                on_close: on_view(cx, |this, _, cx| {
                    this.modal = None;
                    cx.notify();
                }),
            },
        )
        .into_any_element()
    }

    fn compute_info_sha256(&mut self, cx: &mut Context<Self>) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let target_path = match self.modal.as_mut() {
            Some(ActiveModal::Info(d)) if !d.computing_sha256 && !d.entry.is_dir() => {
                d.computing_sha256 = true;
                d.sha256_error = None;
                d.entry.path.clone()
            }
            _ => return,
        };
        cx.notify();
        let rt = self.runtime.handle().clone();
        let path_for_task = target_path.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { stream_sha256(fs, &path_for_task).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::Info(d)) = app.modal.as_mut() {
                    if d.entry.path == target_path {
                        d.computing_sha256 = false;
                        match res {
                            Ok(Ok(hex)) => d.sha256 = Some(hex),
                            Ok(Err(err)) => d.sha256_error = Some(err.to_string()),
                            Err(err) => d.sha256_error = Some(format!("hash task failed: {err}")),
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn generate_info_presign(&mut self, cx: &mut Context<Self>) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let (target_path, ttl) = match self.modal.as_mut() {
            Some(ActiveModal::Info(d)) if !d.presigning && !d.entry.is_dir() => {
                d.presigning = true;
                d.presign_error = None;
                (d.entry.path.clone(), d.presign_ttl_secs)
            }
            _ => return,
        };
        cx.notify();
        let rt = self.runtime.handle().clone();
        let path_for_task = target_path.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { fs.presign_get(&path_for_task, ttl).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::Info(d)) = app.modal.as_mut() {
                    if d.entry.path == target_path {
                        d.presigning = false;
                        match res {
                            Ok(Ok(url)) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                d.presigned_url = Some(url);
                                app.show_toast(Toast::success("Presigned URL copied to clipboard"));
                            }
                            Ok(Err(err)) => d.presign_error = Some(err.to_string()),
                            Err(err) => {
                                d.presign_error = Some(format!("presign task failed: {err}"))
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

async fn stream_sha256(fs: Arc<dyn RemoteFs>, path: &RemotePath) -> CoreResult<String> {
    let mut hasher = Sha256::new();
    if let Some(mut reader) = fs.open_read(path, 0).await? {
        loop {
            let chunk = reader.read_next(HASH_CHUNK_BYTES).await?;
            if chunk.is_empty() {
                break;
            }
            hasher.update(&chunk);
        }
    } else {
        let mut offset = 0u64;
        loop {
            let chunk = fs.read_chunk(path, offset, HASH_CHUNK_BYTES).await?;
            if chunk.is_empty() {
                break;
            }
            offset = offset.saturating_add(chunk.len() as u64);
            hasher.update(&chunk);
        }
    }
    Ok(to_hex(&hasher.finalize()))
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}
