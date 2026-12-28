//! On-demand bookmark TCP reachability ping and recent folder tracking (`F14`).

use std::time::Duration;

use gpui_kit::{Context, Window};
use gravbay_core::ProtocolKind;
use tokio::net::TcpStream;

use crate::app::GravbayApp;
use crate::state::Toast;

const PING_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RECENT_PATHS: usize = 12;

/// Summarize TCP reachability results into a concise toast string.
pub(crate) fn format_ping_summary(ok: usize, total: usize, failed_names: &[String]) -> String {
    if total == 0 {
        return "No host-based bookmarks to ping".to_string();
    }
    if failed_names.is_empty() {
        return format!("All {ok}/{total} bookmarks reachable");
    }
    let preview: Vec<&str> = failed_names.iter().take(2).map(String::as_str).collect();
    let extra = failed_names.len().saturating_sub(2);
    if extra > 0 {
        format!("{ok}/{total} reachable · unreachable: {} (+{extra})", preview.join(", "))
    } else {
        format!("{ok}/{total} reachable · unreachable: {}", preview.join(", "))
    }
}

impl GravbayApp {
    /// Record a visited `(bookmark_name, path)` pair in memory for quick navigation.
    pub(crate) fn record_recent_path(&mut self, bookmark_name: &str, path: &str) {
        let entry = (bookmark_name.to_string(), path.to_string());
        self.recent_paths.retain(|item| item != &entry);
        self.recent_paths.insert(0, entry);
        self.recent_paths.truncate(MAX_RECENT_PATHS);
    }

    /// Run a one-shot parallel TCP ping across all host-based bookmarks (zero idle polling).
    pub(crate) fn ping_all_bookmarks(&mut self, cx: &mut Context<Self>) {
        let targets: Vec<(String, String, u16)> = self
            .bookmarks
            .config
            .bookmarks
            .iter()
            .filter(|b| {
                matches!(
                    b.protocol,
                    ProtocolKind::Sftp | ProtocolKind::Ftp | ProtocolKind::Ftps | ProtocolKind::WebDav
                ) && !b.host.trim().is_empty()
            })
            .map(|b| (b.name.clone(), b.host.trim().to_string(), b.port))
            .collect();
        if targets.is_empty() {
            self.show_toast(Toast::info("No host-based bookmarks to ping"));
            cx.notify();
            return;
        }
        self.show_toast(Toast::info(format!("Pinging {} bookmark(s)…", targets.len())));
        cx.notify();

        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let results = rt
                .spawn(async move {
                    let mut set = tokio::task::JoinSet::new();
                    for (name, host, port) in targets {
                        set.spawn(async move {
                            let ok = tokio::time::timeout(
                                PING_TIMEOUT,
                                TcpStream::connect((host.as_str(), port)),
                            )
                            .await
                            .is_ok_and(|r| r.is_ok());
                            (name, ok)
                        });
                    }
                    let mut out = Vec::new();
                    while let Some(res) = set.join_next().await {
                        if let Ok(item) = res {
                            out.push(item);
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |app, cx| {
                let total = results.len();
                let ok = results.iter().filter(|(_, up)| *up).count();
                let failed: Vec<String> = results
                    .into_iter()
                    .filter(|(_, up)| !*up)
                    .map(|(name, _)| name)
                    .collect();
                let summary = format_ping_summary(ok, total, &failed);
                app.show_toast(if failed.is_empty() {
                    Toast::success(summary)
                } else {
                    Toast::info(summary)
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Pretty-format JSON/TOML or show a readable Markdown outline in the active preview (`F6`).
    pub(crate) fn format_active_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(preview), Some(editor)) = (self.preview.as_ref(), self.preview_editor.as_ref())
        else {
            self.show_toast(Toast::info("Open a JSON, TOML, or Markdown file first"));
            cx.notify();
            return;
        };
        let lang = match preview.content {
            crate::state::preview::PreviewContent::Text { language, .. } => language,
            _ => {
                self.show_toast(Toast::info("Formatting applies to text previews only"));
                cx.notify();
                return;
            }
        };
        let raw = editor.read(cx).value().to_string();
        let lower_name = preview.entry.name.to_ascii_lowercase();
        let formatted = if lower_name.ends_with(".csv") {
            Some(crate::preview_format_extra::format_delimited_table(&raw, ','))
        } else if lower_name.ends_with(".tsv") {
            Some(crate::preview_format_extra::format_delimited_table(&raw, '\t'))
        } else {
            match lang {
                "json" => crate::preview_format::format_json_pretty(&raw),
                "toml" => crate::preview_format::format_toml_pretty(&raw),
                "markdown" => Some(crate::preview_format::format_markdown_outline(&raw)),
                _ => None,
            }
        };
        match formatted {
            Some(out) => {
                editor.update(cx, |s, cx| s.set_value(out, w, cx));
                self.show_toast(Toast::success(format!("Formatted {lang} preview")));
            }
            None => self.show_toast(Toast::info("No formatter available for this file")),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_ping_summary_cleanly() {
        assert_eq!(
            format_ping_summary(0, 0, &[]),
            "No host-based bookmarks to ping"
        );
        assert_eq!(
            format_ping_summary(3, 3, &[]),
            "All 3/3 bookmarks reachable"
        );
        assert_eq!(
            format_ping_summary(1, 3, &["db".into(), "nas".into()]),
            "1/3 reachable · unreachable: db, nas"
        );
    }
}
