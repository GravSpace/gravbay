//! Async action dispatch helpers connecting `GravbayApp` to `TokioRuntime`.

use std::sync::Arc;

use gpui_kit::{AppContext, Context, Entity, Window};
use gravbay_core::{Bookmark, CoreError, CredentialStore, RemoteEntry, RemotePath, SecretString};

use crate::app::GravbayApp;
use crate::keyring_store::KeyringStore;
use crate::ops;
use crate::state::modal::TestConnState;
use crate::state::{HostKeyPrompt, Toast};

pub(crate) fn spawn_connect(
    app: &mut GravbayApp,
    bookmark: Bookmark,
    cx: &mut Context<GravbayApp>,
) {
    let rt = app.runtime.handle().clone();
    let host_keys = Arc::clone(&app.host_keys);
    let tab_id = app.tabs.active_id();
    if let Some(tab) = app.tabs.by_id_mut(tab_id) {
        tab.browser.loading = true;
        tab.status_text = format!("Connecting to {}…", bookmark.host);
    }
    cx.notify();

    let jump_chain = match crate::app_pools_connect::resolve_jump_or_toast(app, &bookmark, cx) {
        Ok(c) => c,
        Err(_) => {
            if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                tab.browser.loading = false;
                tab.status_text = "ProxyJump error".to_string();
            }
            return;
        }
    };
    let bm_for_err = bookmark.clone();
    cx.spawn(async move |this, cx| {
        let result = rt
            .spawn(ops::connect_and_list_with_jump(bookmark, jump_chain, host_keys))
            .await
            .map_err(|err| CoreError::Connection {
                message: err.to_string(),
            })
            .and_then(|r| r);

        let _ = this.update(cx, |app, cx| match result {
            Ok(session) => {
                let quota_fs = Arc::clone(&session.fs);
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.status_text = format!("Connected: {}", session.bookmark.name);
                    tab.bookmark = Some(session.bookmark);
                    tab.fs = Some(session.fs);
                    tab.session_lost = false;
                    tab.quota = None;
                    tab.tree.clear();
                    tab.browser.set_folder(session.home, session.entries, true);
                }
                if app.tabs.active_id() == tab_id {
                    app.sync_queue_session();
                }
                spawn_fetch_quota(app, tab_id, quota_fs, cx);
                app.show_toast(Toast::success("Connected to remote host"));
                cx.notify();
            }
            Err(CoreError::AuthRequired { reason, .. }) => {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.browser.loading = false;
                    tab.status_text = reason;
                }
                app.open_telegram_login(bm_for_err, cx);
            }
            Err(CoreError::UnknownHostKey {
                host,
                port,
                fingerprint,
            }) => {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.browser.loading = false;
                    tab.status_text = "Awaiting host key trust".to_string();
                }
                app.modal = Some(crate::state::ActiveModal::HostKeyConfirm(HostKeyPrompt {
                    bookmark: bm_for_err,
                    host,
                    port,
                    expected: None,
                    actual: fingerprint,
                }));
                cx.notify();
            }
            Err(CoreError::HostKeyMismatch {
                host,
                port,
                expected,
                actual,
            }) => {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.browser.loading = false;
                    tab.status_text = "Host key mismatch — blocked".to_string();
                }
                app.modal = Some(crate::state::ActiveModal::HostKeyConfirm(HostKeyPrompt {
                    bookmark: bm_for_err,
                    host,
                    port,
                    expected: Some(expected),
                    actual,
                }));
                cx.notify();
            }
            Err(err) => {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.browser.loading = false;
                    tab.status_text = "Connection failed".to_string();
                }
                app.show_toast(Toast::error(err.to_string()));
                cx.notify();
            }
        });
    })
    .detach();
}

fn spawn_fetch_quota(
    app: &GravbayApp,
    tab_id: u64,
    fs: Arc<dyn gravbay_core::RemoteFs>,
    cx: &mut Context<GravbayApp>,
) {
    let rt = app.runtime.handle().clone();
    cx.spawn(async move |this, cx| {
        let Ok(Ok(Some(quota))) = rt.spawn(async move { fs.storage_quota().await }).await else {
            return;
        };
        let _ = this.update(cx, |app, cx| {
            if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                tab.quota = Some(quota);
                cx.notify();
            }
        });
    })
    .detach();
}

pub(crate) fn spawn_test_connection(
    app: &mut GravbayApp,
    bookmark: Bookmark,
    transient_secret: Option<SecretString>,
    transient_enc_passphrase: Option<SecretString>,
    cx: &mut Context<GravbayApp>,
) {
    if let Some(secret) = transient_secret {
        if let Err(err) = KeyringStore.set_secret(&bookmark.keychain_key(), &secret) {
            app.show_toast(Toast::error(err.to_string()));
            cx.notify();
            return;
        }
    }
    if let Some(pass) = transient_enc_passphrase {
        if let Err(err) = KeyringStore.set_secret(&bookmark.encryption_keychain_key(), &pass) {
            app.show_toast(Toast::error(err.to_string()));
            cx.notify();
            return;
        }
    }
    let jump_chain = match crate::app_pools_connect::resolve_jump_or_toast(app, &bookmark, cx) {
        Ok(c) => c,
        Err(msg) => {
            if let Some(crate::state::ActiveModal::BookmarkForm(d)) = app.modal.as_mut() {
                d.test_state = TestConnState::Failed(msg);
            }
            return;
        }
    };
    let rt = app.runtime.handle().clone();
    let host_keys = Arc::clone(&app.host_keys);
    let tab_id = app.tabs.active_id();
    app.tabs.active_mut().status_text = format!("Testing {}…", bookmark.host);
    cx.notify();

    cx.spawn(async move |this, cx| {
        let result = rt
            .spawn(ops::test_connection_with_jump(bookmark, jump_chain, host_keys))
            .await
            .map_err(|err| CoreError::Connection {
                message: err.to_string(),
            })
            .and_then(|r| r);

        let _ = this.update(cx, |app, cx| match result {
            Ok(count) => {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.status_text = "Connection test passed".to_string();
                }
                if let Some(crate::state::ActiveModal::BookmarkForm(d)) = app.modal.as_mut() {
                    d.test_state = TestConnState::Ok(count);
                }
                app.show_toast(Toast::success(format!("Connection OK ({count} entries)")));
                cx.notify();
            }
            Err(err) => {
                let msg = err.to_string();
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.status_text = "Connection test failed".to_string();
                }
                if let Some(crate::state::ActiveModal::BookmarkForm(d)) = app.modal.as_mut() {
                    d.test_state = TestConnState::Failed(msg.clone());
                }
                app.show_toast(Toast::error(msg));
                cx.notify();
            }
        });
    })
    .detach();
}

pub(crate) fn spawn_list_dir(
    app: &mut GravbayApp,
    path: RemotePath,
    push_history: bool,
    cx: &mut Context<GravbayApp>,
) {
    let tab_id = app.tabs.active_id();
    let Some(fs) = app.tabs.active().fs.clone() else {
        return;
    };
    let bookmark = app.tabs.active().bookmark.clone();
    let jump_chain = crate::app_pools_connect::resolve_active_jump_chain(app, bookmark.as_ref());
    if let Some(bm) = bookmark.as_ref() {
        app.record_recent_path(&bm.name, path.as_str());
    }
    let host_keys = Arc::clone(&app.host_keys);
    let rt = app.runtime.handle().clone();
    {
        let tab = app.tabs.active_mut();
        tab.browser.loading = true;
        if !push_history {
            tab.tree.clear();
        }
    }
    cx.notify();

    cx.spawn(async move |this, cx| {
        let path_for_req = path.clone();
        let (res, swapped) = rt
            .spawn(crate::reconnect::run_with_reconnect(
                fs,
                bookmark,
                jump_chain,
                host_keys,
                move |client| {
                    let p = path_for_req.clone();
                    async move { ops::list_dir(client, p).await }
                },
            ))
            .await
            .unwrap_or_else(|err| {
                (
                    Err(CoreError::Connection {
                        message: err.to_string(),
                    }),
                    None,
                )
            });
        if let Some(fresh) = swapped {
            let _ = this.update(cx, |app, _| {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.fs = Some(fresh);
                }
                if app.tabs.active_id() == tab_id {
                    app.sync_queue_session();
                }
            });
        }
        apply_listing(&this, cx, tab_id, path, push_history, true, res).await;
    })
    .detach();
}

/// Lazily expand/collapse a directory node inside the Folder Tree view.
pub(crate) fn spawn_tree_toggle(
    app: &mut GravbayApp,
    path: RemotePath,
    cx: &mut Context<GravbayApp>,
) {
    let tab_id = app.tabs.active_id();
    let Some(fs) = app.tabs.active().fs.clone() else {
        return;
    };
    let bookmark = app.tabs.active().bookmark.clone();
    let jump_chain = crate::app_pools_connect::resolve_active_jump_chain(app, bookmark.as_ref());
    let host_keys = Arc::clone(&app.host_keys);
    let need_fetch = app.tabs.active_mut().tree.toggle_expand(&path);
    if !need_fetch {
        cx.notify();
        return;
    }
    let tree_epoch = app.tabs.active().tree.epoch();
    app.tabs.active_mut().tree.mark_loading(&path);
    cx.notify();

    let rt = app.runtime.handle().clone();
    cx.spawn(async move |this, cx| {
        let path_req = path.clone();
        let (res, swapped) = rt
            .spawn(crate::reconnect::run_with_reconnect(
                fs,
                bookmark,
                jump_chain,
                host_keys,
                move |client| {
                    let p = path_req.clone();
                    async move { ops::list_dir(client, p).await }
                },
            ))
            .await
            .unwrap_or_else(|err| {
                (
                    Err(CoreError::Connection {
                        message: err.to_string(),
                    }),
                    None,
                )
            });
        let _ = this.update(cx, |app, cx| {
            if let Some(fresh) = swapped {
                if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                    tab.fs = Some(fresh);
                }
                if app.tabs.active_id() == tab_id {
                    app.sync_queue_session();
                }
            }
            if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                match res {
                    Ok(entries) => {
                        mark_tab_alive(tab);
                        tab.tree.set_children_if_epoch(tree_epoch, path, entries);
                    }
                    Err(err) => {
                        tab.tree.clear_loading(&path);
                        mark_tab_lost_if_dropped(tab, &err, true);
                        app.show_toast(Toast::error(err.to_string()));
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub(crate) fn spawn_fs_mutation<F>(
    app: &mut GravbayApp,
    label: &'static str,
    fut: F,
    cx: &mut Context<GravbayApp>,
) where
    F: std::future::Future<Output = Result<Vec<RemoteEntry>, CoreError>> + Send + 'static,
{
    spawn_fs_mutation_hl(app, label, None, fut, cx);
}

pub(crate) fn spawn_fs_mutation_hl<F>(
    app: &mut GravbayApp,
    label: &'static str,
    highlight: Option<RemotePath>,
    fut: F,
    cx: &mut Context<GravbayApp>,
) where
    F: std::future::Future<Output = Result<Vec<RemoteEntry>, CoreError>> + Send + 'static,
{
    let tab_id = app.tabs.active_id();
    let parent = app.tabs.active().browser.current_path.clone();
    let rt = app.runtime.handle().clone();
    {
        let tab = app.tabs.active_mut();
        tab.browser.loading = true;
        tab.tree.clear();
    }
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = rt
            .spawn(fut)
            .await
            .map_err(|err| CoreError::Connection {
                message: err.to_string(),
            })
            .and_then(|r| r);
        let ok = res.is_ok();
        apply_listing(&this, cx, tab_id, parent, false, false, res).await;
        if ok {
            let _ = this.update(cx, |app, cx| {
                if let (Some(path), Some(tab)) = (highlight, app.tabs.by_id_mut(tab_id)) {
                    tab.browser.mark_highlight(path);
                }
                app.show_toast(Toast::success(label));
                cx.notify();
            });
        }
    })
    .detach();
}

async fn apply_listing(
    this: &gpui_kit::WeakEntity<GravbayApp>,
    cx: &mut gpui_kit::AsyncApp,
    tab_id: u64,
    path: RemotePath,
    push_history: bool,
    from_retried: bool,
    res: Result<Vec<RemoteEntry>, CoreError>,
) {
    let _ = this.update(cx, |app, cx| match res {
        Ok(entries) => {
            if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                mark_tab_alive(tab);
                tab.browser.set_folder(path, entries, push_history);
            }
            cx.notify();
        }
        Err(err) => {
            if let Some(tab) = app.tabs.by_id_mut(tab_id) {
                tab.browser.loading = false;
                mark_tab_lost_if_dropped(tab, &err, from_retried);
            }
            app.show_toast(Toast::error(err.to_string()));
            cx.notify();
        }
    });
}

fn mark_tab_alive(tab: &mut crate::state::tabs::SessionTab) {
    if tab.session_lost {
        tab.session_lost = false;
        if let Some(bm) = tab.bookmark.as_ref() {
            tab.status_text = format!("Connected: {}", bm.name);
        }
    }
}

fn mark_tab_lost_if_dropped(
    tab: &mut crate::state::tabs::SessionTab,
    err: &CoreError,
    from_retried: bool,
) {
    let transport_dead = tab.fs.as_ref().is_some_and(|fs| !fs.is_connected());
    let conn_err = if from_retried {
        err.is_transient()
    } else {
        matches!(err, CoreError::Connection { .. })
    };
    if transport_dead || conn_err {
        tab.session_lost = true;
        tab.status_text = "Disconnected".to_string();
    }
}

pub(crate) fn save_host_key(app: &mut GravbayApp, host: String, port: u16, fingerprint: String) {
    let rt = app.runtime.handle().clone();
    let host_keys = Arc::clone(&app.host_keys);
    rt.spawn(async move {
        let mut guard = host_keys.lock().await;
        guard.trust(&host, port, fingerprint);
        if let Ok(path) = gravbay_core::HostKeyStore::default_path() {
            let _ = guard.save_to(&path);
        }
    });
}

pub(crate) fn create_input(
    window: &mut Window,
    cx: &mut Context<GravbayApp>,
    placeholder: &'static str,
    initial: &str,
) -> Entity<gpui_kit::component::input::InputState> {
    let value = initial.to_string();
    cx.new(|cx| {
        let mut state =
            gpui_kit::component::input::InputState::new(window, cx).placeholder(placeholder);
        if !value.is_empty() {
            state.set_value(value, window, cx);
        }
        state
    })
}

pub(crate) fn create_focused_input(
    window: &mut Window,
    cx: &mut Context<GravbayApp>,
    placeholder: &'static str,
    initial: &str,
) -> Entity<gpui_kit::component::input::InputState> {
    let entity = create_input(window, cx, placeholder, initial);
    entity.update(cx, |s, cx| s.focus(window, cx));
    entity
}
