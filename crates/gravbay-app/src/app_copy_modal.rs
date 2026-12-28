//! Multi-destination `Copy to…` modal controller with editable paths and inline folder picker.

use gpui_kit::component::input::InputEvent;
use gpui_kit::{AnyElement, Context, IntoElement, Window};
use gravbay_core::{RemoteEntry, RemotePath};

use crate::app::{on_view, on_view_arg, GravbayApp};
use crate::app_ops::create_input;
use crate::components::copy_to_modal::{render_copy_to_modal, CopyToCallbacks};
use crate::state::clipboard::{ConnectedTabOption, CopyTarget, CopyToDraft, RemoteClipboard};
use crate::state::{ActiveModal, Toast};
use crate::theme::Palette;

impl GravbayApp {
    /// Open the multi-destination `Copy to…` dialog targeting connected tabs with editable paths.
    pub(crate) fn open_copy_to_modal(
        &mut self,
        entry: Option<RemoteEntry>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(clip) = self.resolve_clip_for_modal(entry, cx) else {
            return;
        };

        let mut tab_options = Vec::new();
        let mut targets = Vec::new();
        let mut next_id = 1_u64;
        for t in self.tabs.tabs() {
            let Some(fs) = t.fs.as_ref() else { continue };
            let label = t
                .bookmark
                .as_ref()
                .map(|b| b.name.clone())
                .unwrap_or_else(|| t.label().to_string());
            let current = t.browser.current_path.to_string();
            tab_options.push(ConnectedTabOption {
                tab_id: t.id,
                label: label.clone(),
                protocol_name: fs.protocol_name(),
                current_path: current.clone(),
            });
            targets.push(CopyTarget {
                id: next_id,
                tab_id: t.id,
                label,
                protocol_name: fs.protocol_name(),
                path_text: current,
                selected: !crate::app_tabs::tab_is_read_only(t),
            });
            next_id += 1;
        }

        if targets.is_empty() {
            self.show_toast(Toast::info("No connected tabs available"));
            cx.notify();
            return;
        }

        self.copy_inputs.clear();
        self.copy_subs.clear();
        self.picker_search_input = None;
        self.picker_search_sub = None;
        let first_id = (targets.len() == 1).then_some(targets[0].id);
        for target in &targets {
            self.register_copy_input(target.id, &target.path_text, w, cx);
        }

        self.modal = Some(ActiveModal::CopyTo(CopyToDraft {
            entry_name: clip.entry.name.clone(),
            is_dir: clip.entry.is_dir(),
            source_label: clip.source_label,
            targets,
            tab_options,
            picker: None,
            overwrite: true,
            next_target_id: next_id,
        }));
        // Auto-open the inline browser & search panel when only 1 destination row exists.
        if let Some(tid) = first_id {
            self.open_copy_picker(tid, w, cx);
        }
        cx.notify();
    }

    fn resolve_clip_for_modal(
        &mut self,
        entry: Option<RemoteEntry>,
        cx: &mut Context<Self>,
    ) -> Option<RemoteClipboard> {
        match entry {
            Some(e) => {
                let tab = self.tabs.active();
                let fs = tab.fs.clone()?;
                let label = tab
                    .bookmark
                    .as_ref()
                    .map(|b| b.name.clone())
                    .unwrap_or_else(|| "Server".to_string());
                let c = RemoteClipboard {
                    source_label: label,
                    source_fs: fs,
                    entry: e,
                };
                self.clipboard = Some(c.clone());
                Some(c)
            }
            None => match self.clipboard.clone() {
                Some(c) => Some(c),
                None => {
                    if let Some(sel) = self.tabs.active().browser.selected_entry().cloned() {
                        self.copy_entry_to_clipboard(sel, cx);
                        self.clipboard.clone()
                    } else {
                        self.show_toast(Toast::info("Select a file or folder first"));
                        cx.notify();
                        None
                    }
                }
            },
        }
    }

    fn register_copy_input(
        &mut self,
        target_id: u64,
        initial: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = create_input(w, cx, "/destination/path", initial);
        let sub = cx.subscribe_in(
            &input,
            w,
            move |this, entity, ev: &InputEvent, w, cx| match ev {
                InputEvent::Change => {
                    let val = entity.read(cx).value().to_string();
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        d.update_path(target_id, val);
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.open_copy_picker(target_id, w, cx);
                }
                _ => {}
            },
        );
        self.copy_inputs.insert(target_id, input);
        self.copy_subs.push(sub);
    }

    pub(crate) fn render_copy_to_modal_view(
        &self,
        p: Palette,
        draft: &CopyToDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reduce = self.bookmarks.config.reduce_motion;
        render_copy_to_modal(
            p,
            draft,
            &self.copy_inputs,
            self.picker_search_input.as_ref(),
            reduce,
            CopyToCallbacks {
                on_toggle_target: on_view_arg(cx, |this, id, _, cx| {
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        d.toggle_target(id);
                        cx.notify();
                    }
                }),
                on_toggle_all: on_view_arg(cx, |this, val, _, cx| {
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        d.set_all_selected(val);
                        cx.notify();
                    }
                }),
                on_add_path_for_tab: on_view_arg(cx, |this, tab_id, w, cx| {
                    this.add_copy_path_row(tab_id, None, w, cx);
                }),
                on_remove_target: on_view_arg(cx, |this, id, _, cx| {
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        if d.remove_target(id) {
                            this.copy_inputs.remove(&id);
                            if d.picker.is_none() {
                                this.picker_search_input = None;
                                this.picker_search_sub = None;
                            }
                            cx.notify();
                        }
                    }
                }),
                on_open_picker: on_view_arg(cx, |this, target_id, w, cx| {
                    this.open_copy_picker(target_id, w, cx);
                }),
                on_picker_nav: on_view_arg(cx, |this, dir, _, cx| {
                    this.navigate_copy_picker(dir, cx);
                }),
                on_picker_search: on_view_arg(cx, |this, from_root, _, cx| {
                    this.run_copy_picker_search(from_root, cx);
                }),
                on_picker_clear_search: on_view(cx, |this, w, cx| {
                    if let Some(input) = &this.picker_search_input {
                        input.update(cx, |s, cx| s.set_value("", w, cx));
                    }
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        if let Some(pk) = d.picker.as_mut() {
                            pk.search_query.clear();
                            pk.search_results.clear();
                            pk.search_active = false;
                            pk.searching = false;
                            pk.error = None;
                        }
                    }
                    cx.notify();
                }),
                on_picker_use_result: on_view_arg(cx, |this, path, w, cx| {
                    this.apply_picker_path(path, w, cx);
                }),
                on_picker_add_result: on_view_arg(cx, |this, path: RemotePath, w, cx| {
                    let tab_id = if let Some(ActiveModal::CopyTo(d)) = this.modal.as_ref() {
                        d.picker.as_ref().map(|pk| pk.tab_id)
                    } else {
                        None
                    };
                    if let Some(tid) = tab_id {
                        this.add_copy_path_row(tid, Some(path.to_string()), w, cx);
                    }
                }),
                on_picker_apply: on_view(cx, |this, w, cx| {
                    let dir = if let Some(ActiveModal::CopyTo(d)) = this.modal.as_ref() {
                        d.picker.as_ref().map(|pk| pk.dir.clone())
                    } else {
                        None
                    };
                    if let Some(path) = dir {
                        this.apply_picker_path(path, w, cx);
                    }
                }),
                on_picker_close: on_view(cx, |this, _, cx| {
                    this.picker_search_input = None;
                    this.picker_search_sub = None;
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        d.picker = None;
                        cx.notify();
                    }
                }),
                on_toggle_overwrite: on_view(cx, |this, _, cx| {
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        d.overwrite = !d.overwrite;
                        cx.notify();
                    }
                }),
                on_cancel: on_view(cx, |this, w, cx| {
                    this.picker_search_input = None;
                    this.picker_search_sub = None;
                    this.copy_inputs.clear();
                    this.copy_subs.clear();
                    this.close_modal_and_refocus(w, cx);
                }),
                on_confirm: on_view(cx, |this, _, cx| {
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.clone() {
                        this.confirm_copy_to(d, cx);
                    }
                }),
            },
        )
        .into_any_element()
    }

    fn add_copy_path_row(
        &mut self,
        tab_id: u64,
        custom_path: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let added = if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
            d.add_path_for_tab(tab_id).map(|id| {
                let initial = custom_path.unwrap_or_else(|| {
                    d.targets
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| t.path_text.clone())
                        .unwrap_or_else(|| "/".to_string())
                });
                d.update_path(id, initial.clone());
                (id, initial)
            })
        } else {
            None
        };
        if let Some((id, initial)) = added {
            self.register_copy_input(id, &initial, w, cx);
            cx.notify();
        }
    }
}
