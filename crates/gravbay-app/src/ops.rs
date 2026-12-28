//! Background SFTP operations executed on `TokioRuntime` without blocking GPUI.

use std::sync::Arc;

use gravbay_core::{
    Bookmark, CoreError, CoreResult, CredentialStore, HostKeyStore, Permissions, ProtocolKind,
    RemoteEntry, RemoteFs, RemotePath, SecretString,
};
use gravbay_protocols::connect_with_jump_chain;
use tokio::sync::Mutex;

use crate::keyring_store::KeyringStore;

/// Fetch the protocol secret used by `gravbay_protocols::connect`.
///
/// For Telegram Drive, `api_hash` is only needed during interactive OTP login;
/// `TelegramClient::connect` consumes the optional payload encryption passphrase.
pub(crate) fn lookup_connect_secret(bookmark: &Bookmark) -> CoreResult<Option<SecretString>> {
    let key = if bookmark.protocol == ProtocolKind::Telegram {
        bookmark.encryption_keychain_key()
    } else {
        bookmark.keychain_key()
    };
    KeyringStore.get_secret(&key)
}

/// Connected remote session plus its home directory and initial listing.
pub struct ConnectedSession {
    pub bookmark: Bookmark,
    pub fs: Arc<dyn RemoteFs>,
    pub home: RemotePath,
    pub entries: Vec<RemoteEntry>,
}

/// Connect a bookmark using an ordered multi-hop `ProxyJump` chain (`N10`) and optional `GBE1` encryption (`N12`).
pub(crate) async fn connect_bookmark_with_chain(
    bookmark: &Bookmark,
    jump_chain: &[Bookmark],
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    let secret = lookup_connect_secret(bookmark)?;
    let jump_secrets: Vec<Option<SecretString>> = jump_chain
        .iter()
        .map(|jb| lookup_connect_secret(jb).ok().flatten())
        .collect();
    let jump_args: Vec<(&Bookmark, Option<&SecretString>)> = jump_chain
        .iter()
        .zip(jump_secrets.iter())
        .map(|(jb, sec)| (jb, sec.as_ref()))
        .collect();
    let enc_pass = if bookmark.encrypt_files && bookmark.protocol != ProtocolKind::Telegram {
        KeyringStore.get_secret(&bookmark.encryption_keychain_key())?
    } else {
        None
    };
    connect_with_jump_chain(
        bookmark,
        secret.as_ref(),
        host_keys,
        &jump_args,
        enc_pass.as_ref(),
    )
    .await
}

/// Connect to a bookmark with optional multi-hop `ProxyJump` chain (`N10`) and `GBE1` encryption (`N12`).
pub async fn connect_and_list_with_jump(
    bookmark: Bookmark,
    jump_chain: Vec<Bookmark>,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<ConnectedSession> {
    let fs = connect_bookmark_with_chain(&bookmark, &jump_chain, host_keys).await?;
    let home = if bookmark.protocol == ProtocolKind::GoogleDrive {
        RemotePath::root()
    } else {
        match &bookmark.initial_path {
            Some(raw) if !raw.trim().is_empty() => RemotePath::parse(raw)?,
            _ => fs.home_dir().await.unwrap_or_else(|_| RemotePath::root()),
        }
    };
    let entries = fs.list(&home).await?;
    Ok(ConnectedSession {
        bookmark,
        fs,
        home,
        entries,
    })
}

/// Test a bookmark connection honoring optional multi-hop `ProxyJump` chain and `GBE1` encryption (`V1`).
pub async fn test_connection_with_jump(
    bookmark: Bookmark,
    jump_chain: Vec<Bookmark>,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<usize> {
    let session = connect_and_list_with_jump(bookmark, jump_chain, host_keys).await?;
    let count = session.entries.len();
    let _ = session.fs.close().await;
    Ok(count)
}

/// List a directory on an already-connected session.
pub async fn list_dir(fs: Arc<dyn RemoteFs>, path: RemotePath) -> CoreResult<Vec<RemoteEntry>> {
    fs.list(&path).await
}

/// Search subdirectories under `base` matching `query` (case-insensitive).
pub async fn search_dirs(
    fs: Arc<dyn RemoteFs>,
    base: RemotePath,
    query: String,
    limit: usize,
) -> CoreResult<Vec<RemotePath>> {
    fs.search_dirs(&base, &query, limit).await
}

/// Perform a directory creation and return the refreshed listing.
pub async fn mkdir_and_refresh(
    fs: Arc<dyn RemoteFs>,
    parent: RemotePath,
    name: String,
) -> CoreResult<Vec<RemoteEntry>> {
    let target = parent.join(name.trim())?;
    fs.mkdir(&target).await?;
    fs.list(&parent).await
}

/// Rename an entry and return the refreshed parent listing.
pub async fn rename_and_refresh(
    fs: Arc<dyn RemoteFs>,
    parent: RemotePath,
    from: RemotePath,
    new_name: String,
) -> CoreResult<Vec<RemoteEntry>> {
    let to = parent.join(new_name.trim())?;
    fs.rename(&from, &to).await?;
    fs.list(&parent).await
}

/// Delete a file or directory (recursively when `recursive` is true) and refresh parent listing.
///
/// If the target is already missing on the server (`NotFound`), still refreshes `parent`
/// so stale ghost rows disappear immediately instead of staying stuck in the UI.
pub async fn delete_and_refresh(
    fs: Arc<dyn RemoteFs>,
    parent: RemotePath,
    target: RemotePath,
    recursive: bool,
) -> CoreResult<Vec<RemoteEntry>> {
    match fs.remove(&target, recursive).await {
        Ok(()) | Err(CoreError::NotFound { .. }) => fs.list(&parent).await,
        Err(err) => Err(err),
    }
}

/// Update POSIX permissions (`chmod`) and return the refreshed parent listing.
pub async fn chmod_and_refresh(
    fs: Arc<dyn RemoteFs>,
    parent: RemotePath,
    target: RemotePath,
    octal: String,
) -> CoreResult<Vec<RemoteEntry>> {
    let perms = Permissions::parse_octal(&octal).ok_or_else(|| CoreError::InvalidPath {
        path: octal,
        reason: "expected 3 or 4 octal digits (e.g. 755 or 0644)".to_string(),
    })?;
    fs.chmod(&target, perms).await?;
    fs.list(&parent).await
}

/// Update an S3/MinIO canned object ACL and return the refreshed parent listing.
pub async fn set_acl_and_refresh(
    fs: Arc<dyn RemoteFs>,
    parent: RemotePath,
    target: RemotePath,
    acl: String,
) -> CoreResult<Vec<RemoteEntry>> {
    fs.set_object_acl(&target, &acl).await?;
    fs.list(&parent).await
}

#[cfg(test)]
mod tests {
    use gravbay_core::{AuthMethod, ProtocolKind};

    use crate::state::BookmarkDraft;

    #[test]
    fn gdrive_bookmark_roundtrip_clears_initial_path_and_preserves_root_and_scope() {
        let mut draft = BookmarkDraft::empty();
        draft.name = "My Drive".to_string();
        draft.protocol = ProtocolKind::GoogleDrive;
        draft.gd_use_custom_oauth = true;
        draft.username = "123.apps.googleusercontent.com".to_string();
        draft.base_path = "/".to_string();
        draft.gd_full_access = true;

        let bm = draft.to_bookmark().expect("valid gdrive bookmark");
        assert_eq!(bm.initial_path, None);
        assert!(matches!(
            &bm.auth,
            AuthMethod::GoogleDrive {
                root_folder,
                full_access: true,
                ..
            } if root_folder == "/"
        ));

        let reopened = BookmarkDraft::from_bookmark(&bm);
        assert_eq!(reopened.base_path, "/");
        assert!(reopened.gd_full_access);
    }

    #[test]
    fn gdrive_legacy_auth_json_defaults_full_access_false() {
        let raw = r#"{"type":"google_drive","client_id":"abc","root_folder":"Backups"}"#;
        let auth: AuthMethod = serde_json::from_str(raw).expect("legacy auth deserializes");
        assert!(matches!(
            auth,
            AuthMethod::GoogleDrive {
                root_folder,
                full_access: false,
                ..
            } if root_folder == "Backups"
        ));
    }
}
