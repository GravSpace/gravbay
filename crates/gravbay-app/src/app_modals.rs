//! Modal state transitions and dispatch for `GravbayApp`.

use gpui_kit::{AnyElement, Context, IntoElement, SharedString, Window};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::{create_focused_input, save_host_key, spawn_connect, spawn_fs_mutation_hl};
use crate::components::conflict_modal::render_conflict_modal;
use crate::components::modals::{
    render_command_palette, render_delete_modal, render_host_key_modal, render_prompt_modal,
    PaletteAction, PromptModalProps,
};
use crate::ops;
use crate::state::{ActiveModal, TextPromptKind};
use crate::theme::Palette;

pub(crate) const PALETTE_ACTIONS: &[PaletteAction] = &[
    PaletteAction {
        id: "new_bookmark",
        label: "New bookmark",
        shortcut: if cfg!(target_os = "macos") {
            "⌘N"
        } else {
            "Ctrl+N"
        },
    },
    PaletteAction {
        id: "new_pool",
        label: "New storage pool",
        shortcut: "",
    },
    PaletteAction {
        id: "new_tab",
        label: "New tab",
        shortcut: if cfg!(target_os = "macos") {
            "⌘T"
        } else {
            "Ctrl+T"
        },
    },
    PaletteAction {
        id: "close_tab",
        label: "Close active tab",
        shortcut: if cfg!(target_os = "macos") {
            "⌘W"
        } else {
            "Ctrl+W"
        },
    },
    PaletteAction {
        id: "preview_selected",
        label: "Preview / edit selected file",
        shortcut: "Space",
    },
    PaletteAction {
        id: "get_info",
        label: "Get file info",
        shortcut: "",
    },
    PaletteAction {
        id: "edit_remote",
        label: "Edit selected file in default editor",
        shortcut: if cfg!(target_os = "macos") {
            "⌘E"
        } else {
            "Ctrl+E"
        },
    },
    PaletteAction {
        id: "import_ssh",
        label: "Import from ~/.ssh/config",
        shortcut: "",
    },
    PaletteAction {
        id: "filter",
        label: "Filter current folder",
        shortcut: "",
    },
    PaletteAction {
        id: "refresh",
        label: "Refresh current folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘R"
        } else {
            "Ctrl+R"
        },
    },
    PaletteAction {
        id: "toggle_hidden",
        label: "Toggle hidden files",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧H"
        } else {
            "Ctrl+Shift+H"
        },
    },
    PaletteAction {
        id: "new_folder",
        label: "Create new folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧N"
        } else {
            "Ctrl+Shift+N"
        },
    },
    PaletteAction {
        id: "copy_item",
        label: "Copy selected file or folder",
        shortcut: if cfg!(target_os = "macos") {
            "⌘C"
        } else {
            "Ctrl+C"
        },
    },
    PaletteAction {
        id: "paste_item",
        label: "Paste copied item here",
        shortcut: if cfg!(target_os = "macos") {
            "⌘V"
        } else {
            "Ctrl+V"
        },
    },
    PaletteAction {
        id: "copy_to_tabs",
        label: "Copy to multiple destinations…",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧V"
        } else {
            "Ctrl+Shift+V"
        },
    },
    PaletteAction {
        id: "copy_path",
        label: "Copy remote path",
        shortcut: if cfg!(target_os = "macos") {
            "⌘⇧C"
        } else {
            "Ctrl+Shift+C"
        },
    },
    PaletteAction {
        id: "upload_files",
        label: "Upload files or folders…",
        shortcut: "",
    },
    PaletteAction {
        id: "download_selected",
        label: "Download selected file…",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_queue",
        label: "Toggle transfer queue",
        shortcut: if cfg!(target_os = "macos") {
            "⌘J"
        } else {
            "Ctrl+J"
        },
    },
    PaletteAction {
        id: "toggle_theme",
        label: "Toggle light / dark theme",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_density",
        label: "Toggle compact / comfortable rows",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_reduce_motion",
        label: "Toggle reduce motion",
        shortcut: "",
    },
    PaletteAction {
        id: "open_settings",
        label: "Open settings…",
        shortcut: "",
    },
    PaletteAction {
        id: "check_updates",
        label: "Check for updates…",
        shortcut: "",
    },
    PaletteAction {
        id: "toggle_auto_updates",
        label: "Toggle automatic update checks",
        shortcut: "",
    },
];

impl GravbayApp {
    pub(crate) fn open_prompt(
        &mut self,
        modal: ActiveModal,
        placeholder: &'static str,
        initial: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_input = Some(create_focused_input(w, cx, placeholder, initial));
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
            ActiveModal::Info(draft) => Some(self.render_info_modal_view(p, draft, cx)),
            ActiveModal::TextPrompt { kind } => {
                let input = self.prompt_input.as_ref()?;
                let (title, sub, label, btn) = match kind {
                    TextPromptKind::NewFolder => (
                        "New folder",
                        Some(SharedString::from(
                            self.tabs.active().browser.current_path.to_string(),
                        )),
                        "Folder name",
                        "Create",
                    ),
                    TextPromptKind::Rename { from } => (
                        "Rename entry",
                        Some(SharedString::from(from.file_name().to_string())),
                        "New name",
                        "Rename",
                    ),
                    TextPromptKind::Filter => (
                        "Filter folder",
                        Some(SharedString::from("Leave empty to show all entries")),
                        "Filename contains",
                        "Apply",
                    ),
                };
                Some(self.render_single_prompt(p, title, sub, label, btn, input, None, cx))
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
                        reduce,
                        on_view_arg(cx, |this, id, w, cx| this.run_palette_action(id, w, cx)),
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
