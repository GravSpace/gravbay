//! Google Drive OAuth 2.0 PKCE interactive login handler for `GravbayApp`.

use std::time::Duration;

use gpui_kit::Context;
use gravbay_core::{CredentialStore, SecretString};
use gravbay_protocols::googledrive::{
    build_authorize_url_for, exchange_code_for_tokens, generate_pkce, resolve_oauth_client,
    run_loopback_callback_for,
};
use serde::Serialize;

use crate::app::GravbayApp;
use crate::keyring_store::KeyringStore;
use crate::state::{ActiveModal, Toast};

#[derive(Serialize)]
struct PackedGoogleSecrets<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    client_secret: Option<&'a str>,
    refresh_token: &'a str,
}

/// Pack optional Google client secret + refresh token as JSON stored in OS keychain.
pub(crate) fn pack_google_secrets(client_secret: Option<&str>, refresh_token: &str) -> String {
    let payload = PackedGoogleSecrets {
        client_secret: client_secret.filter(|s| !s.trim().is_empty()),
        refresh_token: refresh_token.trim(),
    };
    serde_json::to_string(&payload).unwrap_or_else(|_| refresh_token.to_string())
}

impl GravbayApp {
    /// Launch browser-based Google Drive OAuth PKCE consent flow on a local loopback port.
    pub(crate) fn start_google_drive_signin(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::BookmarkForm(base)) = self.modal.clone() else {
            return;
        };
        let draft = self.draft_from_inputs(&base, cx);
        let custom_id = if draft.gd_use_custom_oauth {
            draft.username.trim()
        } else {
            ""
        };
        let custom_secret = (draft.gd_use_custom_oauth && !draft.password.trim().is_empty())
            .then(|| SecretString::new(draft.password.trim().to_string()));
        let oauth = match resolve_oauth_client(custom_id, custom_secret.as_ref()) {
            Ok(o) => o,
            Err(err) => {
                self.show_toast(Toast::error(err.to_string()));
                cx.notify();
                return;
            }
        };
        let pkce = match generate_pkce() {
            Ok(p) => p,
            Err(err) => {
                self.show_toast(Toast::error(err.to_string()));
                cx.notify();
                return;
            }
        };

        if let Some(ActiveModal::BookmarkForm(d)) = self.modal.as_mut() {
            d.gd_signing_in = true;
        }
        let full_access = draft.gd_full_access;
        let bookmark_key_opt = draft.id.as_ref().map(|id| format!("googledrive:{id}"));
        let rt_handle = self.runtime.handle().clone();
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();

        rt_handle.spawn(async move {
            let res = async {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .map_err(|e| format!("failed to bind OAuth callback port: {e}"))?;
                let port = listener
                    .local_addr()
                    .map_err(|e| format!("failed to read callback port: {e}"))?
                    .port();
                let redirect_uri = format!("http://127.0.0.1:{port}");
                let auth_url =
                    build_authorize_url_for(&oauth.client_id, &redirect_uri, &pkce, full_access);
                let _ = open::that(&auth_url);

                let code = run_loopback_callback_for(
                    listener,
                    &pkce.state,
                    Duration::from_secs(180),
                    full_access,
                )
                .await
                .map_err(|e| e.to_string())?;
                let http = reqwest::Client::builder()
                    .timeout(Duration::from_secs(30))
                    .build()
                    .map_err(|e| format!("HTTP client error: {e}"))?;
                let tok = exchange_code_for_tokens(
                    &http,
                    &oauth.client_id,
                    oauth.client_secret.as_ref(),
                    &code,
                    &pkce.verifier,
                    &redirect_uri,
                )
                .await
                .map_err(|e| e.to_string())?;
                let refresh = tok.refresh_token.ok_or_else(|| {
                    "Google did not return a refresh token; revoke access and retry with consent."
                        .to_string()
                })?;
                let secret_to_store = (!oauth.is_builtin)
                    .then(|| oauth.client_secret.as_ref().map(SecretString::expose_secret))
                    .flatten();
                let packed = pack_google_secrets(secret_to_store, &refresh);
                Ok::<String, String>(packed)
            }
            .await;
            let _ = tx.send(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(ActiveModal::BookmarkForm(d)) = app.modal.as_mut() {
                    d.gd_signing_in = false;
                    match res {
                        Ok(packed) => {
                            if let Some(ref key) = bookmark_key_opt {
                                let _ = KeyringStore.set_secret(key, &SecretString::new(packed.clone()));
                            }
                            d.gd_pending_token = Some(packed);
                            d.gd_has_token = true;
                            app.show_toast(Toast::success(
                                "Google Drive authorized — click Save to finish",
                            ));
                        }
                        Err(err) => app.show_toast(Toast::error(err)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
