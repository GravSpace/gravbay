//! Pure batch rename transformation engine and controller (`F11`).

use gpui_kit::{Context, Entity, Window};
use gpui_kit::component::input::InputState;
use gravbay_core::RemotePath;

use crate::app::GravbayApp;
use crate::app_ops::{create_input, spawn_list_dir};
use crate::state::Toast;

/// Parameters driving batch rename preview and execution.
#[derive(Debug, Clone, Default)]
pub struct BatchRenameOpts {
    pub prefix: String,
    pub suffix: String,
    pub find: String,
    pub replace: String,
    pub numbered: bool,
}

/// Interactive state for the Batch Rename modal.
#[derive(Debug, Clone)]
pub struct BatchRenameDraft {
    pub dir: RemotePath,
    pub original_names: Vec<String>,
    pub opts: BatchRenameOpts,
    pub running: bool,
}

/// Bound inputs for the Batch Rename modal.
pub struct BatchRenameInputs {
    pub prefix: Entity<InputState>,
    pub suffix: Entity<InputState>,
    pub find: Entity<InputState>,
    pub replace: Entity<InputState>,
}

/// Split `name` into `(stem, ext_with_dot)` preserving leading dotfiles like `.env`.
fn split_ext(name: &str) -> (&str, &str) {
    if let Some(dot) = name.rfind('.') {
        if dot > 0 {
            return (&name[..dot], &name[dot..]);
        }
    }
    (name, "")
}

/// Compute `(old_name, new_name)` pairs for all names (keeping unchanged names for preview).
pub fn compute_batch_renames(names: &[String], opts: &BatchRenameOpts) -> Vec<(String, String)> {
    let digits = names.len().max(1).to_string().len().max(3);
    names
        .iter()
        .enumerate()
        .map(|(idx, old)| {
            let (raw_stem, ext) = split_ext(old);
            let stem = if !opts.find.is_empty() {
                raw_stem.replace(&opts.find, &opts.replace)
            } else {
                raw_stem.to_string()
            };
            let number = if opts.numbered {
                format!("{:0digits$}_", idx + 1)
            } else {
                String::new()
            };
            let new_name = format!("{number}{}{stem}{}{ext}", opts.prefix, opts.suffix);
            (old.clone(), new_name)
        })
        .collect()
}

impl GravbayApp {
    /// Open the Batch Rename modal for all files currently visible in the active folder.
    pub(crate) fn open_batch_rename_modal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "batch rename", cx) {
            return;
        }
        let tab = self.tabs.active();
        if tab.fs.is_none() {
            return;
        }
        let supports_rename = tab
            .fs
            .as_ref()
            .is_some_and(|fs| fs.capabilities().supports_rename);
        if !supports_rename {
            self.show_toast(Toast::info("This connection does not support rename"));
            cx.notify();
            return;
        }
        let dir = tab.browser.current_path.clone();
        let original_names: Vec<String> = tab
            .browser
            .visible_indices
            .iter()
            .filter_map(|&i| tab.browser.entries.get(i))
            .filter(|e| !e.is_dir())
            .map(|e| e.name.clone())
            .collect();
        if original_names.is_empty() {
            self.show_toast(Toast::info("No files in this folder to batch rename"));
            cx.notify();
            return;
        }
        self.batch_rename_inputs = Some(BatchRenameInputs {
            prefix: create_input(w, cx, "e.g. 2026_", ""),
            suffix: create_input(w, cx, "e.g. _final", ""),
            find: create_input(w, cx, "Text to replace", ""),
            replace: create_input(w, cx, "Replacement", ""),
        });
        self.modal = Some(crate::state::ActiveModal::BatchRename(BatchRenameDraft {
            dir,
            original_names,
            opts: BatchRenameOpts::default(),
            running: false,
        }));
        cx.notify();
    }

    pub(crate) fn sync_batch_rename_opts(&mut self, cx: &Context<Self>) -> Option<BatchRenameDraft> {
        let inputs = self.batch_rename_inputs.as_ref()?;
        let opts = BatchRenameOpts {
            prefix: inputs.prefix.read(cx).value().to_string(),
            suffix: inputs.suffix.read(cx).value().to_string(),
            find: inputs.find.read(cx).value().to_string(),
            replace: inputs.replace.read(cx).value().to_string(),
            numbered: matches!(
                self.modal,
                Some(crate::state::ActiveModal::BatchRename(ref d)) if d.opts.numbered
            ),
        };
        if let Some(crate::state::ActiveModal::BatchRename(d)) = self.modal.as_mut() {
            d.opts = opts;
            return Some(d.clone());
        }
        None
    }

    /// Execute the computed batch renames sequentially to avoid server rate limits.
    pub(crate) fn apply_batch_rename(&mut self, cx: &mut Context<Self>) {
        if !self.guard_tab_writable(self.tabs.active_id(), "batch rename", cx) {
            return;
        }
        let Some(draft) = self.sync_batch_rename_opts(cx) else {
            return;
        };
        if draft.running {
            return;
        }
        let pairs: Vec<(String, String)> = compute_batch_renames(&draft.original_names, &draft.opts)
            .into_iter()
            .filter(|(old, new)| old != new && !new.trim().is_empty())
            .collect();
        if pairs.is_empty() {
            self.show_toast(Toast::info("No filenames changed"));
            cx.notify();
            return;
        }
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        if let Some(crate::state::ActiveModal::BatchRename(d)) = self.modal.as_mut() {
            d.running = true;
        }
        let dir = draft.dir.clone();
        let rt = self.runtime.handle().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (ok_count, err_count) = rt
                .spawn(async move {
                    let mut ok = 0_usize;
                    let mut err = 0_usize;
                    for (old, new) in pairs {
                        let (Ok(from), Ok(to)) = (dir.join(&old), dir.join(&new)) else {
                            err += 1;
                            continue;
                        };
                        match fs.rename(&from, &to).await {
                            Ok(()) => ok += 1,
                            Err(_) => err += 1,
                        }
                    }
                    (ok, err)
                })
                .await
                .unwrap_or((0, 1));
            let _ = this.update(cx, |app, cx| {
                app.modal = None;
                app.batch_rename_inputs = None;
                let msg = if err_count == 0 {
                    format!("Renamed {ok_count} file(s)")
                } else {
                    format!("Renamed {ok_count} file(s), {err_count} failed")
                };
                app.show_toast(if err_count == 0 {
                    Toast::success(msg)
                } else {
                    Toast::error(msg)
                });
                let cur = app.tabs.active().browser.current_path.clone();
                spawn_list_dir(app, cur, false, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_prefix_suffix_replace_and_numbering() {
        let names = vec!["draft-one.png".to_string(), "draft-two.png".to_string()];
        let opts = BatchRenameOpts {
            prefix: "img_".to_string(),
            suffix: "_v2".to_string(),
            find: "draft-".to_string(),
            replace: "".to_string(),
            numbered: true,
        };
        let out = compute_batch_renames(&names, &opts);
        assert_eq!(out[0].1, "001_img_one_v2.png");
        assert_eq!(out[1].1, "002_img_two_v2.png");
    }
}
