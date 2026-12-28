//! Async preview loading, document conversion, syntect editor initialization, and remote save.

use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::{AppContext, Context, Window};
use gravbay_core::entry::format_bytes;
use gravbay_core::{CoreError, RemoteEntry};

use crate::app::GravbayApp;
use crate::preview_convert::{
    convert_office_document, convert_pdf_page, convert_thumbnail, write_preview_file,
    ConvertedPreview,
};
use crate::remote_edit::{download_all_limited, upload_all};
use crate::state::preview::{
    classify_preview_kind, content_hash, detect_syntax_language, is_probably_text, DocumentMode,
    PreviewContent, PreviewKind, PreviewState, MAX_DOC_PREVIEW_BYTES, MAX_IMAGE_PREVIEW_BYTES,
    MAX_TEXT_EDIT_BYTES, MAX_TEXT_PREVIEW_BYTES,
};
use crate::state::Toast;

impl GravbayApp {
    /// Open the right-side preview panel for `entry` (optionally jumping straight into edit mode).
    pub(crate) fn open_preview(
        &mut self,
        entry: RemoteEntry,
        start_editing: bool,
        cx: &mut Context<Self>,
    ) {
        if entry.is_dir() {
            return;
        }
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        if let Some(prev) = &self.preview {
            if prev.dirty {
                self.show_toast(Toast::info("Unsaved edits discarded"));
            }
        }
        self.clear_preview_temp();
        self.preview_editor = None;
        self.preview_editor_sub = None;
        self.preview_dirty_stale = false;
        self.preview_seq = self.preview_seq.wrapping_add(1);
        let rev = self.preview_seq;
        let kind = classify_preview_kind(&entry.name, entry.size);
        let mut state = PreviewState::loading(entry.clone(), rev);

        match kind {
            PreviewKind::Binary => {
                state.content = PreviewContent::Binary {
                    reason:
                        "Binary files cannot be displayed as text. Download or open externally.",
                };
                self.preview = Some(state);
                cx.notify();
                return;
            }
            PreviewKind::TooLarge { limit_bytes } => {
                state.content = PreviewContent::TooLarge {
                    size_bytes: entry.size.unwrap_or(0),
                    limit_bytes,
                };
                self.preview = Some(state);
                cx.notify();
                return;
            }
            PreviewKind::Text | PreviewKind::Image | PreviewKind::Archive | PreviewKind::Document(_) => {}
        }

        self.preview = Some(state);
        cx.notify();

        let rt = self.runtime.handle().clone();
        let remote = entry.path.clone();
        let file_name = entry.name.clone();
        let file_name_req = file_name.clone();
        let max_bytes = match kind {
            PreviewKind::Text => MAX_TEXT_PREVIEW_BYTES,
            PreviewKind::Image => MAX_IMAGE_PREVIEW_BYTES,
            PreviewKind::Archive | PreviewKind::Document(_) => MAX_DOC_PREVIEW_BYTES,
            PreviewKind::Binary | PreviewKind::TooLarge { .. } => 0,
        };
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let bytes = download_all_limited(fs.as_ref(), &remote, Some(max_bytes)).await?;
                    let converted = match kind {
                        PreviewKind::Document(mode) => {
                            let bytes_len = bytes.len() as u64;
                            let (dir, source) = write_preview_file(rev, &file_name_req, &bytes)
                                .map_err(|msg| CoreError::Io(std::io::Error::other(msg)))?;
                            drop(bytes);
                            let out = match mode {
                                DocumentMode::Pdf => convert_pdf_page(&source, &dir, 1).await,
                                DocumentMode::TextExtract => {
                                    convert_office_document(&source, &dir).await
                                }
                                DocumentMode::Thumbnail => convert_thumbnail(&source, &dir).await,
                            };
                            Ok::<_, CoreError>((Some((dir, bytes_len)), Some(out), Vec::new()))
                        }
                        _ => Ok((None, None, bytes)),
                    }?;
                    Ok::<_, CoreError>(converted)
                })
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);

            let _ = this.update(cx, |app, cx| {
                let is_current = app.preview.as_ref().is_some_and(|p| p.revision == rev);
                if !is_current {
                    return;
                }
                match res {
                    Ok((doc_meta, Some(converted), _)) => {
                        let (dir, bytes_len) = doc_meta.unwrap_or_default_pair();
                        if let Some(p) = app.preview.as_mut() {
                            p.temp_dir = dir;
                        }
                        app.apply_converted_preview(converted, bytes_len, cx);
                    }
                    Ok((_, None, bytes)) => {
                        app.apply_preview_bytes(kind, &file_name, bytes, start_editing, cx);
                    }
                    Err(err) => {
                        if let Some(p) = app.preview.as_mut() {
                            p.content = PreviewContent::Error(err.to_string());
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Render a different page for an already-downloaded PDF preview.
    pub(crate) fn turn_pdf_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (rev, dir, source, current_page, bytes_len) = {
            let Some(p) = &self.preview else {
                return;
            };
            let Some(dir) = p.temp_dir.clone() else {
                return;
            };
            let PreviewContent::Image {
                pdf_page: Some(page),
                source_path: Some(src),
                bytes_len,
                ..
            } = &p.content
            else {
                return;
            };
            (p.revision, dir, src.clone(), *page, *bytes_len)
        };
        let next = (current_page as isize + delta).max(1) as usize;
        if next == current_page {
            return;
        }
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let out = rt
                .spawn(async move { convert_pdf_page(&source, &dir, next).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                let is_current = app.preview.as_ref().is_some_and(|p| p.revision == rev);
                if !is_current {
                    return;
                }
                match out {
                    Ok(ConvertedPreview::Image {
                        png_path,
                        page: Some(pnum),
                        source_path,
                    }) => {
                        if let Some(p) = app.preview.as_mut() {
                            p.content = PreviewContent::Image {
                                temp_path: png_path,
                                bytes_len,
                                pdf_page: Some(pnum),
                                source_path: Some(source_path),
                            };
                        }
                        cx.notify();
                    }
                    _ => {
                        app.show_toast(Toast::info(format!("No page {next} available")));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn apply_converted_preview(
        &mut self,
        converted: ConvertedPreview,
        bytes_len: u64,
        cx: &mut Context<Self>,
    ) {
        match converted {
            ConvertedPreview::Text(text) => {
                let baseline_hash = content_hash(&text);
                self.pending_editor_text = Some((text, "plaintext"));
                if let Some(p) = self.preview.as_mut() {
                    p.content = PreviewContent::Text {
                        language: "plaintext",
                        baseline_hash,
                        editable: false,
                    };
                    p.editing = false;
                    p.dirty = false;
                }
            }
            ConvertedPreview::Image {
                png_path,
                page,
                source_path,
            } => {
                if let Some(p) = self.preview.as_mut() {
                    p.content = PreviewContent::Image {
                        temp_path: png_path,
                        bytes_len,
                        pdf_page: page,
                        source_path: Some(source_path),
                    };
                }
            }
            ConvertedPreview::Unavailable(reason) => {
                if let Some(p) = self.preview.as_mut() {
                    p.content = PreviewContent::Binary { reason };
                }
            }
        }
        cx.notify();
    }

    fn apply_preview_bytes(
        &mut self,
        kind: PreviewKind,
        file_name: &str,
        bytes: Vec<u8>,
        start_editing: bool,
        cx: &mut Context<Self>,
    ) {
        match kind {
            PreviewKind::Image => match write_preview_file(self.preview_seq, file_name, &bytes) {
                Ok((dir, path)) => {
                    if let Some(p) = self.preview.as_mut() {
                        p.temp_dir = Some(dir);
                        p.content = PreviewContent::Image {
                            temp_path: path,
                            bytes_len: bytes.len() as u64,
                            pdf_page: None,
                            source_path: None,
                        };
                    }
                }
                Err(err) => {
                    if let Some(p) = self.preview.as_mut() {
                        p.content = PreviewContent::Error(err);
                    }
                }
            },
            PreviewKind::Archive => match crate::preview_format::preview_archive_bytes(file_name, &bytes) {
                Ok(listing) => {
                    let baseline_hash = content_hash(&listing);
                    self.pending_editor_text = Some((listing, "plaintext"));
                    if let Some(p) = self.preview.as_mut() {
                        p.content = PreviewContent::Text {
                            language: "plaintext",
                            baseline_hash,
                            editable: false,
                        };
                        p.editing = false;
                        p.dirty = false;
                    }
                }
                Err(reason) => {
                    if let Some(p) = self.preview.as_mut() {
                        p.content = PreviewContent::Binary { reason };
                    }
                }
            },
            PreviewKind::Text => {
                if !is_probably_text(&bytes) {
                    if let Some(p) = self.preview.as_mut() {
                        p.content = PreviewContent::Binary {
                            reason: "File contains binary data and cannot be edited as UTF-8 text.",
                        };
                    }
                    cx.notify();
                    return;
                }
                let is_read_only = self
                    .tabs
                    .active()
                    .bookmark
                    .as_ref()
                    .is_some_and(|b| b.read_only);
                let editable = (bytes.len() as u64) <= MAX_TEXT_EDIT_BYTES && !is_read_only;
                let text = match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
                };
                let language = detect_syntax_language(file_name);
                let baseline_hash = content_hash(&text);
                self.pending_editor_text = Some((text, language));
                if let Some(p) = self.preview.as_mut() {
                    p.content = PreviewContent::Text {
                        language,
                        baseline_hash,
                        editable,
                    };
                    p.editing = start_editing && editable;
                    p.dirty = false;
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Lazily construct the `EditorState` during render when we have `&mut Window`.
    pub(crate) fn ensure_preview_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, language)) = self.pending_editor_text.take() else {
            return;
        };
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .soft_wrap(false)
                .default_value(text)
        });
        let sub = cx.subscribe(&editor, |this, _, ev: &InputEvent, _| {
            if matches!(ev, InputEvent::Change) {
                this.preview_dirty_stale = true;
            }
        });
        self.preview_editor = Some(editor);
        self.preview_editor_sub = Some(sub);
        self.preview_dirty_stale = false;
    }

    /// Refresh dirty flag by comparing current editor text hash against baseline.
    pub(crate) fn sync_preview_dirty(&mut self, cx: &Context<Self>) {
        self.preview_dirty_stale = false;
        let (Some(preview), Some(editor)) = (self.preview.as_mut(), self.preview_editor.as_ref())
        else {
            return;
        };
        if let PreviewContent::Text {
            baseline_hash,
            editable: true,
            ..
        } = preview.content
        {
            let current = editor.read(cx).value();
            preview.dirty = content_hash(current.as_ref()) != baseline_hash;
        }
    }

    /// Save edited text from the in-app editor back to the remote server.
    pub(crate) fn save_active_preview(&mut self, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "saving edits", cx) {
            return;
        }
        let (Some(fs), Some(editor)) = (self.tabs.active().fs.clone(), self.preview_editor.clone())
        else {
            return;
        };
        let Some(preview) = self.preview.as_mut() else {
            return;
        };
        if !preview.is_text_editable() || preview.saving {
            return;
        }
        let content = editor.read(cx).value().to_string();
        let new_hash = content_hash(&content);
        let bytes = content.into_bytes();
        let byte_len = bytes.len() as u64;
        let remote = preview.entry.path.clone();
        let saved_path = remote.clone();
        let name = preview.entry.name.clone();
        let rev = preview.revision;
        preview.saving = true;
        cx.notify();

        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { upload_all(fs.as_ref(), &remote, &bytes).await })
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);

            let _ = this.update(cx, |app, cx| {
                let is_current = app.preview.as_ref().is_some_and(|p| p.revision == rev);
                if let Some(p) = app.preview.as_mut().filter(|p| p.revision == rev) {
                    p.saving = false;
                    if res.is_ok() {
                        if let PreviewContent::Text { baseline_hash, .. } = &mut p.content {
                            *baseline_hash = new_hash;
                        }
                        p.entry.size = Some(byte_len);
                        p.entry.modified = Some(chrono::Utc::now());
                        p.dirty = false;
                    }
                }
                if res.is_ok() {
                    app.tabs.active_mut().browser.update_entry_meta(
                        &saved_path,
                        byte_len,
                        chrono::Utc::now(),
                    );
                }
                match res {
                    Ok(()) if is_current => {
                        app.show_toast(Toast::success(format!(
                            "Saved {name} ({})",
                            format_bytes(byte_len)
                        )));
                    }
                    Err(err) => {
                        app.show_toast(Toast::error(format!("Save failed: {err}")));
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Close the preview panel and remove all cached temp preview files/directories.
    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        self.clear_preview_temp();
        self.preview = None;
        self.preview_editor = None;
        self.preview_editor_sub = None;
        self.preview_dirty_stale = false;
        self.pending_editor_text = None;
        cx.notify();
    }

    pub(crate) fn clear_preview_temp(&mut self) {
        if let Some(prev) = &self.preview {
            if let Some(dir) = &prev.temp_dir {
                let _ = std::fs::remove_dir_all(dir);
            } else if let PreviewContent::Image { temp_path, .. } = &prev.content {
                let _ = std::fs::remove_file(temp_path);
            }
        }
    }
}

trait OptPairExt {
    fn unwrap_or_default_pair(self) -> (Option<std::path::PathBuf>, u64);
}

impl OptPairExt for Option<(std::path::PathBuf, u64)> {
    fn unwrap_or_default_pair(self) -> (Option<std::path::PathBuf>, u64) {
        match self {
            Some((dir, len)) => (Some(dir), len),
            None => (None, 0),
        }
    }
}
