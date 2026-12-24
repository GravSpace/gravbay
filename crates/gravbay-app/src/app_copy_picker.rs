//! Inline folder picker navigation, search, and async listing for `Copy to…`.

use gpui_kit::component::input::InputEvent;
use gpui_kit::{Context, Window};
use gravbay_core::{CoreError, RemotePath};

use crate::app::GravbayApp;
use crate::app_ops::create_focused_input;
use crate::ops;
use crate::state::clipboard::FolderPickerState;
use crate::state::ActiveModal;

const SEARCH_RESULT_LIMIT: usize = 50;

impl GravbayApp {
    pub(crate) fn ensure_picker_search_input(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input = create_focused_input(w, cx, "Search folder name or /path…", "");
        let sub = cx.subscribe_in(
            &input,
            w,
            move |this, entity, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    let val = entity.read(cx).value().to_string();
                    if let Some(ActiveModal::CopyTo(d)) = this.modal.as_mut() {
                        if let Some(pk) = d.picker.as_mut() {
                            pk.search_query = val.clone();
                            pk.error = None;
                            if val.trim().is_empty() {
                                pk.search_active = false;
                                pk.search_results.clear();
                                pk.searching = false;
                            }
                        }
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.run_copy_picker_search(false, cx);
                }
                _ => {}
            },
        );
        self.picker_search_input = Some(input);
        self.picker_search_sub = Some(sub);
    }

    pub(crate) fn apply_picker_path(
        &mut self,
        path: RemotePath,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path_str = path.to_string();
        let target_id = if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
            let tid = d.picker.as_ref().map(|pk| pk.target_id);
            if let Some(id) = tid {
                d.update_path(id, path_str.clone());
            }
            tid
        } else {
            None
        };
        if let Some(tid) = target_id {
            if let Some(input) = self.copy_inputs.get(&tid).cloned() {
                input.update(cx, |s, cx| s.set_value(path_str, w, cx));
            }
            if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
                d.picker = None;
            }
            self.picker_search_input = None;
            self.picker_search_sub = None;
            cx.notify();
        }
    }

    pub(crate) fn open_copy_picker(
        &mut self,
        target_id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let info = if let Some(ActiveModal::CopyTo(d)) = self.modal.as_ref() {
            d.targets.iter().find(|t| t.id == target_id).map(|t| {
                let dir =
                    RemotePath::parse(t.path_text.trim()).unwrap_or_else(|_| RemotePath::root());
                (t.tab_id, dir)
            })
        } else {
            None
        };
        let Some((tab_id, dir)) = info else { return };
        if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
            d.picker = Some(FolderPickerState {
                target_id,
                tab_id,
                dir: dir.clone(),
                subfolders: Vec::new(),
                loading: true,
                search_query: String::new(),
                search_results: Vec::new(),
                search_active: false,
                searching: false,
                search_seq: 0,
                error: None,
            });
        }
        self.ensure_picker_search_input(w, cx);
        cx.notify();
        self.fetch_copy_picker_dir(target_id, tab_id, dir, cx);
    }

    pub(crate) fn navigate_copy_picker(&mut self, dir: RemotePath, cx: &mut Context<Self>) {
        let ids = if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
            d.picker.as_mut().map(|pk| {
                pk.dir = dir.clone();
                pk.loading = true;
                pk.search_active = false;
                pk.searching = false;
                pk.error = None;
                pk.subfolders.clear();
                (pk.target_id, pk.tab_id)
            })
        } else {
            None
        };
        let Some((target_id, tab_id)) = ids else {
            return;
        };
        cx.notify();
        self.fetch_copy_picker_dir(target_id, tab_id, dir, cx);
    }

    pub(crate) fn run_copy_picker_search(&mut self, from_root: bool, cx: &mut Context<Self>) {
        let raw_query = self
            .picker_search_input
            .as_ref()
            .map(|e| e.read(cx).value().to_string())
            .unwrap_or_default();
        let trimmed = raw_query.trim();
        if !from_root && trimmed.starts_with('/') {
            if let Ok(path) = RemotePath::parse(trimmed) {
                self.navigate_copy_picker(path, cx);
                return;
            }
        }
        let req = if let Some(ActiveModal::CopyTo(d)) = self.modal.as_mut() {
            d.picker.as_mut().map(|pk| {
                pk.search_seq = pk.search_seq.wrapping_add(1);
                pk.search_query = raw_query.clone();
                pk.search_active = true;
                pk.searching = true;
                pk.error = None;
                pk.search_results.clear();
                let base = if from_root {
                    RemotePath::root()
                } else {
                    pk.dir.clone()
                };
                (pk.target_id, pk.tab_id, base, pk.search_seq)
            })
        } else {
            None
        };
        let Some((target_id, tab_id, base, seq)) = req else {
            return;
        };
        let Some(fs) = self
            .tabs
            .tabs()
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.fs.clone())
        else {
            return;
        };
        cx.notify();
        let rt = self.runtime.handle().clone();
        let query = trimmed.to_string();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(ops::search_dirs(fs, base, query, SEARCH_RESULT_LIMIT))
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::CopyTo(d)) = app.modal.as_mut() {
                    if let Some(pk) = d.picker.as_mut() {
                        if pk.target_id == target_id && pk.search_seq == seq {
                            pk.searching = false;
                            match res {
                                Ok(paths) => pk.search_results = paths,
                                Err(err) => pk.error = Some(err.to_string()),
                            }
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn fetch_copy_picker_dir(
        &mut self,
        target_id: u64,
        tab_id: u64,
        dir: RemotePath,
        cx: &mut Context<Self>,
    ) {
        let Some(fs) = self
            .tabs
            .tabs()
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.fs.clone())
        else {
            return;
        };
        let rt = self.runtime.handle().clone();
        cx.spawn(async move |this, cx| {
            let dir_req = dir.clone();
            let res = rt
                .spawn(ops::list_dir(fs, dir_req))
                .await
                .map_err(|e| CoreError::Connection {
                    message: e.to_string(),
                })
                .and_then(|r| r);
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::CopyTo(d)) = app.modal.as_mut() {
                    if let Some(pk) = d.picker.as_mut() {
                        if pk.target_id == target_id && pk.dir == dir {
                            pk.loading = false;
                            match res {
                                Ok(entries) => {
                                    pk.subfolders =
                                        entries.into_iter().filter(|e| e.is_dir()).collect();
                                }
                                Err(err) => pk.error = Some(err.to_string()),
                            }
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }
}
