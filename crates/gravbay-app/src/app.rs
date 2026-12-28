//! Root coordinator view delegating panels to `app_view.rs`, modals to `app_modals.rs`, and preview to `app_preview.rs`.

use std::sync::Arc;

use gpui_kit::component::input::{EditorState, InputState};
use gpui_kit::{
    div, px, ClipboardItem, Context, Entity, FocusHandle, IntoElement, ParentElement, Render,
    Styled, Subscription, Window,
};
use gravbay_core::HostKeyStore;
use gravbay_transfer::{QueueSnapshot, RetryPolicy, TransferQueue, TransferStateStore};
use tokio::sync::Mutex;

use crate::app_ops::spawn_list_dir;
use crate::app_transfers::start_transfer_poller;
use crate::components::bookmark_modal::BookmarkFormInputs;
use crate::components::preview_panel::{render_preview_panel, PreviewPanelCallbacks};
use crate::components::status_bar::render_status_bar;
use crate::components::toast::render_toast;
use crate::components::transfer_filter::TransferFilter;
use crate::components::{ArgCallback, UiCallback};
use crate::motion::animate_pane_switch;
use crate::remote_edit::RemoteEditManager;
use crate::runtime::TokioRuntime;
use crate::state::{
    ActiveModal, BookmarkDraft, BookmarksState, PreviewState, RemoteClipboard, TabManager,
    TextPromptKind, Toast,
};
use crate::theme::{resolve_is_dark, sync_component_theme, Palette};

pub(crate) fn on_view(
    cx: &Context<GravbayApp>,
    f: impl Fn(&mut GravbayApp, &mut Window, &mut Context<GravbayApp>) + 'static,
) -> UiCallback {
    let view = cx.entity();
    Box::new(move |w, cx| view.update(cx, |this, cx| f(this, w, cx)))
}

pub(crate) fn on_view_arg<T: 'static>(
    cx: &Context<GravbayApp>,
    f: impl Fn(&mut GravbayApp, T, &mut Window, &mut Context<GravbayApp>) + 'static,
) -> ArgCallback<T> {
    let view = cx.entity();
    Box::new(move |arg, w, cx| view.update(cx, |this, cx| f(this, arg, w, cx)))
}

/// Root GPUI view coordinating bookmarks, multi-tab sessions, transfers, preview, and modals.
pub struct GravbayApp {
    pub(crate) runtime: TokioRuntime,
    pub(crate) host_keys: Arc<Mutex<HostKeyStore>>,
    pub(crate) remote_edit: Arc<Mutex<RemoteEditManager>>,
    pub(crate) bookmarks: BookmarksState,
    pub(crate) tabs: TabManager,
    pub(crate) modal: Option<ActiveModal>,
    pub(crate) toast: Option<Toast>,
    pub(crate) is_dark: bool,
    pub(crate) sidebar_open: bool,
    pub(crate) pinned_collapsed: bool,
    pub(crate) collapsed_groups: std::collections::HashSet<String>,
    pub(crate) transfer_queue: TransferQueue,
    pub(crate) transfer_snapshot: QueueSnapshot,
    pub(crate) transfer_panel_open: bool,
    pub(crate) transfer_filter: TransferFilter,
    pub(crate) filter_open: bool,
    pub(crate) filter_input: Option<Entity<InputState>>,
    pub(crate) filter_sub: Option<Subscription>,
    pub(crate) conflict_apply_all: bool,
    pub(crate) prompt_input: Option<Entity<InputState>>,
    pub(crate) bm_inputs: Option<BookmarkFormInputs>,
    pub(crate) bm_advanced_open: bool,
    pub(crate) tg_auth: Option<crate::app_telegram_auth::ActiveTelegramAuth>,
    pub(crate) tg_access_input: Option<Entity<InputState>>,
    pub(crate) pool_name_input: Option<Entity<InputState>>,
    pub(crate) pool_key_input: Option<Entity<InputState>>,
    pub(crate) pool_revealed_key: Option<gravbay_core::SecretString>,
    pub(crate) pool_reveal_gen: u64,
    pub(crate) pool_clients:
        std::collections::HashMap<String, Arc<gravbay_protocols::pool::PoolClient>>,
    pub(crate) preview: Option<PreviewState>,
    pub(crate) preview_editor: Option<Entity<EditorState>>,
    pub(crate) preview_editor_sub: Option<Subscription>,
    pub(crate) preview_dirty_stale: bool,
    pub(crate) pending_editor_text: Option<(String, &'static str)>,
    pub(crate) preview_seq: u64,
    pub(crate) clipboard: Option<RemoteClipboard>,
    pub(crate) browser_focus: FocusHandle,
    pub(crate) chmod_sub: Option<Subscription>,
    pub(crate) copy_inputs: std::collections::HashMap<u64, Entity<InputState>>,
    pub(crate) copy_subs: Vec<Subscription>,
    pub(crate) batch_rename_inputs: Option<crate::app_batch_rename::BatchRenameInputs>,
    pub(crate) recent_paths: Vec<(String, String)>,
    pub(crate) dual_pane_open: bool,
    pub(crate) dual_tab_id: Option<u64>,
    pub(crate) dual_pane_limit: usize,
    pub(crate) verify_tracker: Arc<std::sync::Mutex<crate::app_verify::VerifyTracker>>,
    pub(crate) picker_search_input: Option<Entity<InputState>>,
    pub(crate) picker_search_sub: Option<Subscription>,
    pub(crate) tab_switch_seq: u64,
    pub(crate) available_update: Option<crate::updater::UpdateInfo>,
    pub(crate) checking_update: bool,
    pub(crate) update_speed_bps: u64,
}

impl Drop for GravbayApp {
    fn drop(&mut self) {
        self.transfer_queue.flush_state_now();
        self.clear_preview_temp();
    }
}

impl GravbayApp {
    pub fn new(runtime: TokioRuntime, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bookmarks = BookmarksState::load();
        let host_keys = HostKeyStore::default_path()
            .and_then(|p| HostKeyStore::load_from(&p))
            .unwrap_or_default();
        let is_dark = resolve_is_dark(bookmarks.config.theme, window.appearance());
        sync_component_theme(is_dark, cx);
        let tabs = TabManager::new(bookmarks.config.show_hidden_files);
        let state_path = TransferStateStore::default_path().ok();
        let transfer_queue = TransferQueue::new(
            runtime.handle().clone(),
            bookmarks.config.max_concurrent_transfers,
            bookmarks.config.default_conflict_rule,
            RetryPolicy::default(),
            state_path,
        );
        transfer_queue.set_bandwidth_limit_kbps(bookmarks.config.max_bandwidth_kbps);
        let transfer_snapshot = transfer_queue.snapshot();
        let browser_focus = cx.focus_handle();
        window.focus(&browser_focus, cx);
        let app = Self {
            runtime,
            host_keys: Arc::new(Mutex::new(host_keys)),
            remote_edit: Arc::new(Mutex::new(RemoteEditManager::new())),
            bookmarks,
            tabs,
            modal: None,
            toast: None,
            is_dark,
            sidebar_open: true,
            pinned_collapsed: false,
            collapsed_groups: std::collections::HashSet::new(),
            transfer_queue,
            transfer_snapshot,
            transfer_panel_open: false,
            transfer_filter: TransferFilter::default(),
            filter_open: false,
            filter_input: None,
            filter_sub: None,
            conflict_apply_all: false,
            prompt_input: None,
            bm_inputs: None,
            bm_advanced_open: false,
            tg_auth: None,
            tg_access_input: None,
            pool_name_input: None,
            pool_key_input: None,
            pool_revealed_key: None,
            pool_reveal_gen: 0,
            pool_clients: std::collections::HashMap::new(),
            preview: None,
            preview_editor: None,
            preview_editor_sub: None,
            preview_dirty_stale: false,
            pending_editor_text: None,
            preview_seq: 0,
            clipboard: None,
            browser_focus,
            chmod_sub: None,
            copy_inputs: std::collections::HashMap::new(),
            copy_subs: Vec::new(),
            batch_rename_inputs: None,
            recent_paths: Vec::new(),
            dual_pane_open: false,
            dual_tab_id: None,
            dual_pane_limit: 500,
            verify_tracker: Arc::new(std::sync::Mutex::new(
                crate::app_verify::VerifyTracker::default(),
            )),
            picker_search_input: None,
            picker_search_sub: None,
            tab_switch_seq: 0,
            available_update: None,
            checking_update: false,
            update_speed_bps: 0,
        };
        start_transfer_poller(&app, cx);
        app.spawn_startup_update_check(cx);
        app
    }

    pub(crate) fn show_toast(&mut self, toast: Toast) {
        self.toast = Some(toast);
    }

    pub(crate) fn close_modal_and_refocus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        self.prompt_input = None;
        self.bm_inputs = None;
        self.tg_access_input = None;
        self.pool_name_input = None;
        self.pool_revealed_key = None;
        self.chmod_sub = None;
        self.copy_inputs.clear();
        self.copy_subs.clear();
        self.picker_search_input = None;
        self.picker_search_sub = None;
        w.focus(&self.browser_focus, cx);
        cx.notify();
    }

    pub(crate) fn run_palette_action(
        &mut self,
        id: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal = None;
        self.prompt_input = None;
        match id {
            "new_bookmark" => self.open_bookmark_form(BookmarkDraft::empty(), w, cx),
            "new_pool" => {
                self.open_pool_modal(None, crate::state::pool::PoolModalTab::Members, w, cx);
            }
            "batch_rename" => self.open_batch_rename_modal(w, cx),
            "format_preview" => self.format_active_preview(w, cx),
            "open_ssh_terminal" => self.open_ssh_terminal_active(cx),
            "ping_all" => self.ping_all_bookmarks(cx),
            "toggle_dual_pane" => self.toggle_dual_pane(cx),
            "folder_sync" => self.open_folder_sync_modal(cx),
            "import_ssh" => match self.bookmarks.import_ssh_config() {
                Ok(n) => self.show_toast(Toast::success(format!("Imported {n} SSH host(s)"))),
                Err(err) => self.show_toast(Toast::error(err.to_string())),
            },
            "filter" => {
                let current = self.tabs.active().browser.filter.clone();
                self.open_prompt(
                    ActiveModal::TextPrompt {
                        kind: TextPromptKind::Filter,
                    },
                    "Filter filename (empty clears)…",
                    &current,
                    w,
                    cx,
                );
            }
            "refresh" => {
                let path = self.tabs.active().browser.current_path.clone();
                spawn_list_dir(self, path, false, cx);
            }
            "toggle_hidden" => self.tabs.active_mut().browser.toggle_hidden(),
            "new_folder" if self.tabs.active().fs.is_some() => {
                self.open_prompt(
                    ActiveModal::TextPrompt {
                        kind: TextPromptKind::NewFolder,
                    },
                    "Folder name",
                    "",
                    w,
                    cx,
                );
            }
            "new_tab" => self.open_new_tab(cx),
            "close_tab" => {
                let id = self.tabs.active_id();
                self.close_tab(id, cx);
            }
            "preview_selected" => {
                if let Some(entry) = self.tabs.active().browser.selected_entry().cloned() {
                    if !entry.is_dir() {
                        self.open_preview(entry, false, cx);
                    }
                }
            }
            "get_info" => {
                if let Some(entry) = self.tabs.active().browser.selected_entry().cloned() {
                    self.open_info_modal(entry);
                }
            }
            "edit_remote" => self.start_remote_edit(cx),
            "copy_item" => self.copy_selected_to_clipboard(cx),
            "paste_item" => self.paste_clipboard_here(cx),
            "copy_to_tabs" => self.open_copy_to_modal(None, w, cx),
            "copy_path" => self.copy_selected_path(cx),
            "upload_files" => self.prompt_upload_files(cx),
            "download_selected" => self.prompt_download_selected(cx),
            "toggle_queue" => self.transfer_panel_open = !self.transfer_panel_open,
            "toggle_theme" => self.toggle_theme(cx),
            "toggle_reduce_motion" => self.toggle_reduce_motion(cx),
            "toggle_density" => self.toggle_row_density(cx),
            "open_settings" => {
                self.open_settings_modal(crate::state::modal::SettingsTab::General, cx);
            }
            "check_updates" => self.check_updates_manual(cx),
            "toggle_auto_updates" => {
                let next = !self.bookmarks.config.auto_check_updates;
                self.bookmarks.config.auto_check_updates = next;
                let _ = self.bookmarks.save();
                self.show_toast(Toast::info(if next {
                    "Automatic update checks enabled"
                } else {
                    "Automatic update checks disabled"
                }));
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn copy_selected_path(&mut self, cx: &mut Context<Self>) {
        let browser = &self.tabs.active().browser;
        let path = browser
            .selected_entry()
            .map(|e| e.path.to_string())
            .unwrap_or_else(|| browser.current_path.to_string());
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
        self.show_toast(Toast::success(format!("Copied {path}")));
    }

    fn build_preview_slot(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let preview = self.preview.as_ref()?;
        let reduce = self.bookmarks.config.reduce_motion;
        Some(
            render_preview_panel(
                p,
                preview,
                self.preview_editor.as_ref(),
                reduce,
                PreviewPanelCallbacks {
                    on_toggle_edit: on_view(cx, |this, _, cx| {
                        if let Some(pv) = this.preview.as_mut() {
                            if pv.is_text_editable() {
                                pv.editing = !pv.editing;
                                cx.notify();
                            }
                        }
                    }),
                    on_save: on_view(cx, |this, _, cx| this.save_active_preview(cx)),
                    on_open_external: on_view(cx, |this, _, cx| this.start_remote_edit(cx)),
                    on_download: on_view(cx, |this, _, cx| this.prompt_download_selected(cx)),
                    on_toggle_expand: on_view(cx, |this, _, cx| {
                        if let Some(pv) = this.preview.as_mut() {
                            pv.expanded = !pv.expanded;
                            cx.notify();
                        }
                    }),
                    on_info: on_view(cx, |this, _, cx| {
                        if let Some(entry) = this.preview.as_ref().map(|pv| pv.entry.clone()) {
                            this.open_info_modal(entry);
                            cx.notify();
                        }
                    }),
                    on_close: on_view(cx, |this, _, cx| this.close_preview(cx)),
                    on_prev_page: on_view(cx, |this, _, cx| this.turn_pdf_page(-1, cx)),
                    on_next_page: on_view(cx, |this, _, cx| this.turn_pdf_page(1, cx)),
                },
            )
            .into_any_element(),
        )
    }
}

impl Render for GravbayApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.toast.as_ref().is_some_and(Toast::is_expired) {
            self.toast = None;
        }
        self.ensure_preview_editor(window, cx);
        if matches!(self.modal, Some(ActiveModal::TelegramLogin(_))) {
            self.ensure_tg_inputs(window, cx);
        }
        if self.preview_dirty_stale {
            self.sync_preview_dirty(cx);
        }

        let reduce = self.bookmarks.config.reduce_motion;
        let p = if self.is_dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        let tab_bar = self.build_tab_bar(p, cx);
        let nav_bar = self.build_nav_bar(p, cx);
        let toolbar = self.build_toolbar(p, cx);
        let file_list = self.build_file_list(p, cx);
        let tab = self.tabs.active();
        let status_text = tab.status_text.clone();
        let item_count = tab.browser.visible_indices.len();
        let connected = tab.fs.is_some();

        let quota = tab.quota;
        let status = render_status_bar(
            p,
            item_count,
            connected,
            quota.as_ref(),
            &self.transfer_snapshot.summary,
            &status_text,
            self.transfer_panel_open,
            reduce,
            self.available_update.as_ref().map(|u| u.version.as_str()),
            on_view(cx, |this, _, cx| this.open_update_modal(cx)),
            on_view(cx, |this, _, cx| {
                this.transfer_panel_open = !this.transfer_panel_open;
                cx.notify();
            }),
        );
        let transfer_panel = self.build_transfer_panel(p, reduce, cx);

        let pinned_bar = self.build_pinned_paths_bar(p, cx);
        let list_with_filter = {
            let mut col = div().flex_1().min_h(px(0.0)).flex().flex_col();
            if let Some(pin) = pinned_bar {
                col = col.child(pin);
            }
            if let Some(bar) = self.build_filter_bar(p, cx) {
                col = col.child(bar);
            }
            col.child(file_list).into_any_element()
        };
        let mut content_row = div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .child(self.build_browser_pane(p, toolbar, list_with_filter, cx));
        if let Some(dual_el) = self.build_dual_pane_slot(p, cx) {
            content_row = content_row.child(dual_el);
        }
        if let Some(preview_el) = self.build_preview_slot(p, cx) {
            content_row = content_row.child(preview_el);
        }

        let mut pane = div()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(p.bg_pane)
            .border_t_1()
            .border_color(p.border_subtle)
            .overflow_hidden();
        if self.sidebar_open {
            pane = pane.rounded_tl(px(20.0)).border_l_1();
        }
        pane = pane.child(animate_pane_switch(
            content_row,
            self.tab_switch_seq,
            reduce,
        ));
        if let Some(panel) = transfer_panel {
            pane = pane.child(panel);
        }
        pane = pane.child(status);

        let mut body = div().flex_1().min_h(px(0.0)).flex();
        if self.sidebar_open {
            body = body.child(self.build_sidebar(p, cx));
        }
        body = body.child(pane);

        let shell = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg_window)
            .text_color(p.text_primary);
        let mut root = self
            .attach_actions(shell, cx)
            .child(tab_bar)
            .child(nav_bar)
            .child(body);

        if let Some(modal_el) = self.render_modal(p, cx) {
            root = root.child(modal_el);
        }
        if let Some(toast) = &self.toast {
            root = root.child(render_toast(
                p,
                toast,
                reduce,
                on_view(cx, |this, _, cx| {
                    this.toast = None;
                    cx.notify();
                }),
            ));
        }
        root
    }
}
