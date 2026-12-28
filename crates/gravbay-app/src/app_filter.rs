//! Collapsible inline filename filter bar (`⌘F` / `Ctrl+F`) for the file browser.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    div, px, AppContext, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window,
};

use crate::app::{on_view, GravbayApp};
use crate::icons::icon;
use crate::theme::Palette;

impl GravbayApp {
    /// Open (or focus) the inline filename filter bar for the active browser tab.
    pub(crate) fn open_filter_bar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active().fs.is_none() {
            return;
        }
        let current = self.tabs.active().browser.filter.clone();
        if let Some(input) = self.filter_input.clone() {
            input.update(cx, |state, cx| {
                if state.value().as_ref() != current {
                    state.set_value(current, w, cx);
                }
                state.focus(w, cx);
            });
            self.filter_open = true;
            cx.notify();
            return;
        }
        let input = cx.new(|cx| {
            let mut state = InputState::new(w, cx).placeholder("Filter filename…");
            state.set_value(current, w, cx);
            state
        });
        let sub = cx.subscribe(&input, |this, entity, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let query = entity.read(cx).value().to_string();
                this.tabs.active_mut().browser.set_filter(query);
                cx.notify();
            }
        });
        input.update(cx, |state, cx| state.focus(w, cx));
        self.filter_input = Some(input);
        self.filter_sub = Some(sub);
        self.filter_open = true;
        cx.notify();
    }

    /// Close the inline filter bar and clear the active filename filter.
    pub(crate) fn close_filter_bar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.filter_open = false;
        self.tabs.active_mut().browser.set_filter(String::new());
        if let Some(input) = self.filter_input.clone() {
            input.update(cx, |state, cx| state.set_value(String::new(), w, cx));
        }
        w.focus(&self.browser_focus, cx);
        cx.notify();
    }

    /// Run instant SQLite cross-folder search (`N5`) when backend supports `RemoteFs::search`.
    pub(crate) fn run_cross_folder_search(&mut self, cx: &mut Context<Self>) {
        let Some(fs) = self.tabs.active().fs.clone() else {
            return;
        };
        let query = self.tabs.active().browser.filter.trim().to_string();
        if query.is_empty() {
            self.show_toast(crate::state::Toast::info(
                "Type a filename keyword first to search all folders",
            ));
            cx.notify();
            return;
        }
        let tab_id = self.tabs.active_id();
        let rt = self.runtime.handle().clone();
        self.show_toast(crate::state::Toast::info(format!(
            "Searching all folders for \"{query}\"…"
        )));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { fs.search(&query, 150).await }).await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(Ok(hits)) => {
                        let count = hits.len();
                        if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                            let cur = tab.browser.current_path.clone();
                            tab.browser.set_folder(cur, hits, false);
                            tab.status_text = format!("{count} cross-folder match(es)");
                        }
                        app.show_toast(crate::state::Toast::success(format!(
                            "Found {count} file(s) across indexed folders"
                        )));
                    }
                    Ok(Err(gravbay_core::CoreError::Unsupported { .. })) => {
                        app.show_toast(crate::state::Toast::info(
                            "Cross-folder search is available on indexed backends (Telegram Drive & Storage Pools)",
                        ));
                    }
                    Ok(Err(err)) => app.show_toast(crate::state::Toast::error(err.to_string())),
                    Err(err) => {
                        app.show_toast(crate::state::Toast::error(format!("Search failed: {err}")))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Render the quiet inline filter bar when open (`None` keeps zero chrome when idle).
    pub(crate) fn build_filter_bar(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.filter_open {
            return None;
        }
        let input = self.filter_input.as_ref()?;
        let tab = self.tabs.active();
        let total = tab.browser.entries.len();
        let shown = tab.browser.visible_indices.len();
        let has_query = !tab.browser.filter.is_empty();
        let jump_parent = tab
            .browser
            .selected_entry()
            .and_then(|e| e.path.parent())
            .filter(|par| par != &tab.browser.current_path);
        let on_jump_parent = jump_parent.clone().map(|target| {
            on_view(cx, move |this, _, cx| {
                crate::app_ops::spawn_list_dir(this, target.clone(), true, cx);
            })
        });
        let on_search_all = on_view(cx, |this, _, cx| this.run_cross_folder_search(cx));
        let on_close = on_view(cx, |this, w, cx| this.close_filter_bar(w, cx));

        Some(
            div()
                .w_full()
                .h(px(36.0))
                .px(px(14.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .border_b_1()
                .border_color(p.border_subtle)
                .bg(p.bg_pane)
                .child(icon(IconName::Search, 13.5, p.text_muted))
                .child(div().flex_1().min_w(px(0.0)).child(Input::new(input)))
                .when(has_query, |el| {
                    el.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(p.text_muted)
                            .child(format!("{shown} / {total}")),
                    )
                    .child(
                        div()
                            .id("browser-filter-all-folders")
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(999.0))
                            .bg(p.bg_pill_idle)
                            .border_1()
                            .border_color(p.border_subtle)
                            .text_size(px(11.0))
                            .text_color(p.text_secondary)
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.bg_hover).text_color(p.text_primary))
                            .on_click(move |_, w, cx| on_search_all(w, cx))
                            .child("All folders"),
                    )
                })
                .when(true, |mut el| {
                    if let Some(cb) = on_jump_parent {
                        el = el.child(
                            div()
                                .id("browser-filter-open-parent")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(999.0))
                                .bg(p.bg_pill_active)
                                .border_1()
                                .border_color(p.accent)
                                .text_size(px(11.0))
                                .text_color(p.accent)
                                .cursor_pointer()
                                .hover(move |s| s.opacity(0.88))
                                .on_click(move |_, w, cx| cb(w, cx))
                                .child("Open folder"),
                        );
                    }
                    el
                })
                .child(
                    div()
                        .id("browser-filter-close")
                        .w(px(22.0))
                        .h(px(22.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .hover(move |s| s.bg(p.bg_hover))
                        .cursor_pointer()
                        .on_click(move |_, w, cx| on_close(w, cx))
                        .child(icon(IconName::Close, 12.5, p.text_muted)),
                ),
        )
    }
}

trait DivWhenExt: Sized {
    fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond {
            f(self)
        } else {
            self
        }
    }
}

impl DivWhenExt for gpui_kit::Div {}
