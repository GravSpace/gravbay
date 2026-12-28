//! Modal state transitions and dispatch for `GravbayApp`.

use gpui_kit::{AnyElement, Context, IntoElement, SharedString, Window};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::{create_focused_input, save_host_key, spawn_connect, spawn_fs_mutation_hl};
use crate::components::conflict_modal::render_conflict_modal;
use crate::components::modals::{
    render_command_palette, render_delete_modal, render_host_key_modal, render_prompt_modal,
    PromptModalProps,
};
use crate::ops;
use crate::palette_actions::PALETTE_ACTIONS;
use crate::state::{ActiveModal, TextPromptKind};
use crate::theme::Palette;

impl GravbayApp {
    pub(crate) fn open_prompt(
        &mut self,
        modal: ActiveModal,
        placeholder: &'static str,
        initial: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_secret = matches!(
            modal,
            ActiveModal::TextPrompt {
                kind: TextPromptKind::ExportGbePassphrase
                    | TextPromptKind::ImportGbePassphrase { .. }
            }
        );
        let input = create_focused_input(w, cx, placeholder, initial);
        if is_secret {
            input.update(cx, |s, cx| s.set_masked(true, w, cx));
        }
        self.prompt_input = Some(input);
        self.modal = Some(modal);
        cx.notify();
    }

    fn confirm_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.prompt_input.clone() else {
            return;
        };
        let val = input.read(cx).value().to_string();
        match self.modal.take() {
            Some(ActiveModal::TextPrompt {
                kind: TextPromptKind::Filter,
            }) => {
                self.tabs.active_mut().browser.set_filter(val);
                self.prompt_input = None;
                cx.notify();
                return;
            }
            Some(ActiveModal::TextPrompt {
                kind: TextPromptKind::NewFolder,
            }) => {
                if !self.guard_tab_writable(self.tabs.active_id(), "create folder", cx) {
                    self.prompt_input = None;
                    return;
                }
                if let Some(fs) = self.tabs.active().fs.clone() {
                    let parent = self.tabs.active().browser.current_path.clone();
                    let hl = parent.join(val.trim()).ok();
                    spawn_fs_mutation_hl(
                        self,
                        "Folder created",
                        hl,
                        ops::mkdir_and_refresh(fs, parent, val),
                        cx,
                    );
                }
            }
            Some(ActiveModal::TextPrompt {
                kind: TextPromptKind::Rename { from },
            }) => {
                if !self.guard_tab_writable(self.tabs.active_id(), "rename", cx) {
                    self.prompt_input = None;
                    return;
                }
                if let Some(fs) = self.tabs.active().fs.clone() {
                    let parent = self.tabs.active().browser.current_path.clone();
                    let hl = parent.join(val.trim()).ok();
                    spawn_fs_mutation_hl(
                        self,
                        "Entry renamed",
                        hl,
                        ops::rename_and_refresh(fs, parent, from, val),
                        cx,
                    );
                }
            }
            Some(ActiveModal::TextPrompt {
                kind: TextPromptKind::ExportGbePassphrase,
            }) => {
                self.prompt_input = None;
                self.export_bookmarks_encrypted_with_pass(gravbay_core::SecretString::new(val), cx);
                return;
            }
            Some(ActiveModal::TextPrompt {
                kind: TextPromptKind::ImportGbePassphrase { path },
            }) => {
                self.prompt_input = None;
                self.import_gbe_with_pass(path, gravbay_core::SecretString::new(val), cx);
                return;
            }
            other => self.modal = other,
        }
        self.prompt_input = None;
    }

    pub(crate) fn render_modal(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let reduce = self.bookmarks.config.reduce_motion;
        match self.modal.as_ref()? {
            ActiveModal::BookmarkForm(draft) => self.render_bm_modal(p, draft, cx),
            ActiveModal::TelegramLogin(draft) => self.render_tg_login_modal(p, draft, cx),
            ActiveModal::TelegramAccess(draft) => self.render_tg_access_modal(p, draft, cx),
            ActiveModal::HostKeyConfirm(prompt) => Some(
                render_host_key_modal(
                    p,
                    prompt,
                    reduce,
                    on_view(cx, |this, _, cx| {
                        this.modal = None;
                        cx.notify();
                    }),
                    on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::HostKeyConfirm(pr)) = this.modal.take() {
                            save_host_key(this, pr.host, pr.port, pr.actual);
                            spawn_connect(this, pr.bookmark, cx);
                        }
                    }),
                )
                .into_any_element(),
            ),
            ActiveModal::Conflict(conflict) => {
                let job_id = conflict.job_id;
                Some(
                    render_conflict_modal(
                        p,
                        conflict,
                        self.conflict_apply_all,
                        reduce,
                        on_view(cx, |this, _, cx| {
                            this.conflict_apply_all = !this.conflict_apply_all;
                            cx.notify();
                        }),
                        on_view_arg(cx, move |this, action, _, cx| {
                            this.resolve_conflict_modal(job_id, action, cx);
                        }),
                    )
                    .into_any_element(),
                )
            }
            ActiveModal::CopyTo(draft) => Some(self.render_copy_to_modal_view(p, draft, cx)),
            ActiveModal::Chmod(draft) => Some(self.render_chmod_modal_view(p, draft, cx)),
            ActiveModal::ConfirmDelete { name, is_dir, .. } => Some(
                render_delete_modal(
                    p,
                    name,
                    *is_dir,
                    reduce,
                    on_view(cx, |this, _, cx| {
                        this.modal = None;
                        cx.notify();
                    }),
                    on_view(cx, |this, _, cx| {
                        if let Some(ActiveModal::ConfirmDelete { path, is_dir, .. }) =
                            this.modal.take()
                        {
                            if !this.guard_tab_writable(this.tabs.active_id(), "delete", cx) {
                                return;
                            }
                            let close_pv = this.preview.as_ref().is_some_and(|pv| {
                                pv.entry.path == path
                                    || (is_dir
                                        && pv
                                            .entry
                                            .path
                                            .as_str()
                                            .starts_with(&format!("{}/", path.as_str())))
                            });
                            if close_pv {
                                this.close_preview(cx);
                            }
                            if let Some(fs) = this.tabs.active().fs.clone() {
                                let parent = this.tabs.active().browser.current_path.clone();
                                let msg = if is_dir {
                                    "Folder and contents deleted"
                                } else {
                                    "File deleted"
                                };
                                spawn_fs_mutation_hl(
                                    this,
                                    msg,
                                    None,
                                    ops::delete_and_refresh(fs, parent, path, is_dir),
                                    cx,
                                );
                            }
                        }
                    }),
                )
                .into_any_element(),
            ),
            ActiveModal::Update(draft) => Some(self.render_update_modal_view(p, draft, cx)),
            ActiveModal::Settings { tab } => Some(self.render_settings_modal_view(p, *tab, cx)),
            ActiveModal::PoolManager(draft) => self.render_pool_modal_view(p, draft, cx),
            ActiveModal::BatchRename(draft) => {
                let inputs = self.batch_rename_inputs.as_ref()?;
                Some(
                    crate::components::batch_rename_modal::render_batch_rename_modal(
                        p,
                        draft,
                        inputs,
                        reduce,
                        crate::components::batch_rename_modal::BatchRenameCallbacks {
                            on_toggle_numbered: on_view(cx, |this, _, cx| {
                                if let Some(ActiveModal::BatchRename(d)) = this.modal.as_mut() {
                                    d.opts.numbered = !d.opts.numbered;
                                }
                                let _ = this.sync_batch_rename_opts(cx);
                                cx.notify();
                            }),
                            on_refresh_preview: on_view(cx, |this, _, cx| {
                                let _ = this.sync_batch_rename_opts(cx);
                                cx.notify();
                            }),
                            on_apply: on_view(cx, |this, _, cx| this.apply_batch_rename(cx)),
                            on_cancel: on_view(cx, |this, _, cx| {
                                this.modal = None;
                                this.batch_rename_inputs = None;
                                cx.notify();
                            }),
                        },
                    )
                    .into_any_element(),
                )
            }
            ActiveModal::FolderSync(draft) => Some(
                crate::components::folder_sync_modal::render_folder_sync_modal(
                    p,
                    draft,
                    reduce,
                    crate::components::folder_sync_modal::FolderSyncCallbacks {
                        on_toggle_ignore: on_view(cx, |this, _, cx| this.toggle_sync_ignore(cx)),
                        on_toggle_mirror: on_view(cx, |this, _, cx| this.toggle_sync_mirror(cx)),
                        on_toggle_recursive: on_view(cx, |this, _, cx| {
                            this.toggle_sync_recursive(cx)
                        }),
                        on_toggle_item: on_view_arg(cx, |this, idx, _, cx| {
                            this.toggle_sync_item(idx, cx);
                        }),
                        on_sync: on_view(cx, |this, _, cx| this.run_folder_sync(cx)),
                        on_cancel: on_view(cx, |this, _, cx| this.cancel_folder_sync(cx)),
                    },
                )
                .into_any_element(),
            ),
            ActiveModal::Info(draft) => Some(self.render_info_modal_view(p, draft, cx)),
            ActiveModal::TextPrompt { kind } => {
                let input = self.prompt_input.as_ref()?;
                let (title, sub, label, btn, masked) = match kind {
                    TextPromptKind::NewFolder => (
                        "New folder",
                        Some(SharedString::from(
                            self.tabs.active().browser.current_path.to_string(),
                        )),
                        "Folder name",
                        "Create",
                        false,
                    ),
                    TextPromptKind::Rename { from } => (
                        "Rename entry",
                        Some(SharedString::from(from.file_name().to_string())),
                        "New name",
                        "Rename",
                        false,
                    ),
                    TextPromptKind::Filter => (
                        "Filter folder",
                        Some(SharedString::from("Leave empty to show all entries")),
                        "Filename contains",
                        "Apply",
                        false,
                    ),
                    TextPromptKind::ExportGbePassphrase => (
                        "Export encrypted backup",
                        Some(SharedString::from(
                            "Independent passphrase — required when importing this .gbe file",
                        )),
                        "Backup passphrase",
                        "Choose file…",
                        true,
                    ),
                    TextPromptKind::ImportGbePassphrase { path } => (
                        "Unlock encrypted backup",
                        Some(SharedString::from(
                            path.file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "backup.gbe".to_string()),
                        )),
                        "Backup passphrase",
                        "Decrypt & import",
                        true,
                    ),
                };
                Some(self.render_single_prompt(p, title, sub, label, btn, masked, input, None, cx))
            }
            ActiveModal::CommandPalette { query } => {
                let input = self.prompt_input.as_ref()?;
                let q = input.read(cx).value().to_string();
                let active_q = if q.is_empty() { query.clone() } else { q };
                Some(
                    render_command_palette(
                        p,
                        input,
                        &active_q,
                        PALETTE_ACTIONS,
                        &self.recent_paths,
                        reduce,
                        on_view_arg(cx, |this, id, w, cx| this.run_palette_action(id, w, cx)),
                        on_view_arg(cx, |this, (bm_name, path_str): (String, String), _, cx| {
                            this.modal = None;
                            this.prompt_input = None;
                            if this
                                .tabs
                                .active()
                                .bookmark
                                .as_ref()
                                .is_some_and(|b| b.name == bm_name)
                                && this.tabs.active().fs.is_some()
                            {
                                if let Ok(rp) = gravbay_core::RemotePath::parse(&path_str) {
                                    crate::app_ops::spawn_list_dir(this, rp, true, cx);
                                }
                            } else if let Some(bm) = this
                                .bookmarks
                                .config
                                .bookmarks
                                .iter()
                                .find(|b| b.name == bm_name)
                                .cloned()
                            {
                                spawn_connect(this, bm, cx);
                            }
                            cx.notify();
                        }),
                        on_view(cx, |this, _, cx| {
                            this.modal = None;
                            this.prompt_input = None;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_single_prompt(
        &self,
        p: Palette,
        title: &'static str,
        subtitle: Option<SharedString>,
        field_label: &'static str,
        confirm_label: &'static str,
        masked: bool,
        input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
        extra_hint: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        render_prompt_modal(
            p,
            PromptModalProps {
                title,
                subtitle,
                field_label,
                confirm_label,
                extra_hint,
                masked,
                reduce_motion: self.bookmarks.config.reduce_motion,
            },
            input,
            on_view(cx, |this, _, cx| {
                this.modal = None;
                this.prompt_input = None;
                cx.notify();
            }),
            on_view(cx, |this, _, cx| this.confirm_prompt(cx)),
        )
        .into_any_element()
    }
}
