//! Encrypted bookmark backup (`GBE1`) and multi-client import helpers (`N9`).

use std::path::PathBuf;

use gpui_kit::{Context, PathPromptOptions, Window};
use gravbay_core::{Bookmark, BookmarkGroup, SecretString};
use serde::{Deserialize, Serialize};

use crate::app::GravbayApp;
use crate::state::{ActiveModal, TextPromptKind, Toast};

#[derive(Serialize, Deserialize)]
pub(crate) struct BackupDoc {
    pub(crate) version: u32,
    pub(crate) groups: Vec<BookmarkGroup>,
    pub(crate) bookmarks: Vec<Bookmark>,
}

impl GravbayApp {
    /// Prompt for a dedicated passphrase before exporting a `GBE1`-encrypted `.gbe` backup (`V6`).
    pub(crate) fn prompt_export_gbe_passphrase(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_prompt(
            ActiveModal::TextPrompt {
                kind: TextPromptKind::ExportGbePassphrase,
            },
            "Enter backup passphrase",
            "",
            w,
            cx,
        );
    }

    /// Export bookmarks as a `GBE1`-encrypted `.gbe` file protected by a dedicated passphrase (`V6`).
    pub(crate) fn export_bookmarks_encrypted_with_pass(
        &mut self,
        pass: SecretString,
        cx: &mut Context<Self>,
    ) {
        if pass.expose_secret().is_empty() {
            self.show_toast(Toast::error("Backup passphrase cannot be empty"));
            cx.notify();
            return;
        }
        let start = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&start, Some("gravbay-bookmarks.gbe"));
        let doc = BackupDoc {
            version: 1,
            groups: self.bookmarks.config.groups.clone(),
            bookmarks: self.bookmarks.config.bookmarks.clone(),
        };
        let count = doc.bookmarks.len();
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                return;
            };
            let res = rt
                .spawn_blocking(move || {
                    let json = serde_json::to_vec_pretty(&doc)
                        .map_err(|e| format!("serialize failed: {e}"))?;
                    let sealed = gravbay_protocols::bookmark_io::seal_backup_gbe1(&json, &pass)
                        .map_err(|e| format!("encrypt failed: {e}"))?;
                    std::fs::write(&path, sealed).map_err(|e| format!("write failed: {e}"))
                })
                .await
                .unwrap_or_else(|e| Err(format!("export task failed: {e}")));
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(()) => app.show_toast(Toast::success(format!(
                        "Exported {count} bookmark(s) (GBE1 encrypted)"
                    ))),
                    Err(err) => app.show_toast(Toast::error(err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Decrypt and merge a `GBE1`-encrypted `.gbe` backup using the supplied passphrase (`V6`).
    pub(crate) fn import_gbe_with_pass(
        &mut self,
        path: PathBuf,
        pass: SecretString,
        cx: &mut Context<Self>,
    ) {
        if pass.expose_secret().is_empty() {
            self.show_toast(Toast::error("Backup passphrase cannot be empty"));
            cx.notify();
            return;
        }
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let parsed = rt
                .spawn_blocking(move || {
                    let bytes = std::fs::read(&path).map_err(|e| format!("read failed: {e}"))?;
                    Self::decode_backup_bytes(&bytes, Some(&pass))
                })
                .await
                .unwrap_or_else(|e| Err(format!("import task failed: {e}")));
            let _ = this.update(cx, |app, cx| {
                match parsed {
                    Ok(doc) => {
                        let mut existing: std::collections::HashSet<String> = app
                            .bookmarks
                            .config
                            .groups
                            .iter()
                            .map(|g| g.name.clone())
                            .collect();
                        for g in doc.groups {
                            if existing.insert(g.name.clone()) {
                                app.bookmarks.config.groups.push(g);
                            }
                        }
                        let added = app.merge_bookmark_list(doc.bookmarks);
                        let _ = app.bookmarks.save();
                        app.show_toast(Toast::success(format!("Imported {added} new bookmark(s)")));
                    }
                    Err(err) => app.show_toast(Toast::error(err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Import bookmarks from FileZilla XML, Cyberduck `.duck`, WinSCP `.ini`, or `rclone.conf`.
    pub(crate) fn import_foreign_bookmarks_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select FileZilla .xml, Cyberduck .duck, WinSCP .ini, or rclone.conf".into()),
        });
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parsed = rt
                .spawn_blocking(move || {
                    let raw =
                        std::fs::read_to_string(&path).map_err(|e| format!("read failed: {e}"))?;
                    gravbay_protocols::bookmark_io::import_foreign_bookmarks(&file_name, &raw)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(format!("import task failed: {e}")));
            let _ = this.update(cx, |app, cx| {
                match parsed {
                    Ok(list) if list.is_empty() => {
                        app.show_toast(Toast::info("No supported bookmarks found in file"))
                    }
                    Ok(list) => {
                        let added = app.merge_bookmark_list(list);
                        let _ = app.bookmarks.save();
                        app.show_toast(Toast::success(format!("Imported {added} bookmark(s)")));
                    }
                    Err(err) => app.show_toast(Toast::error(err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn merge_bookmark_list(&mut self, list: Vec<Bookmark>) -> usize {
        let mut ids: std::collections::HashSet<String> = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .map(|b| b.id.clone())
            .collect();
        let mut groups: std::collections::HashSet<String> = self
            .bookmarks
            .config
            .groups
            .iter()
            .map(|g| g.name.clone())
            .collect();
        let mut added = 0_usize;
        for bm in list {
            if let Some(ref g) = bm.group {
                if groups.insert(g.clone()) {
                    self.bookmarks.config.groups.push(BookmarkGroup {
                        name: g.clone(),
                        collapsed: false,
                    });
                }
            }
            if ids.insert(bm.id.clone()) {
                self.bookmarks.config.bookmarks.push(bm);
                added += 1;
            }
        }
        added
    }

    /// Attempt to decode either plaintext JSON or a `GBE1`-encrypted bookmark backup blob.
    pub(crate) fn decode_backup_bytes(
        bytes: &[u8],
        passphrase: Option<&SecretString>,
    ) -> Result<BackupDoc, String> {
        let plain = if gravbay_protocols::bookmark_io::is_gbe1_backup(bytes) {
            let pw = passphrase
                .ok_or_else(|| "Encrypted .gbe backup requires a backup passphrase".to_string())?;
            gravbay_protocols::bookmark_io::open_backup_gbe1(bytes, pw)
                .map_err(|e| format!("decrypt failed: {e}"))?
        } else {
            bytes.to_vec()
        };
        serde_json::from_slice::<BackupDoc>(&plain)
            .map_err(|e| format!("invalid bookmarks backup JSON: {e}"))
    }
}
