//! Background SFTP operations executed on `TokioRuntime` without blocking GPUI.

use std::sync::Arc;

use gravbay_core::{
    Bookmark, CoreError, CoreResult, CredentialStore, HostKeyStore, Permissions, ProtocolKind,
    RemoteEntry, RemoteFs, RemotePath, SecretString,
};
use gravbay_protocols::connect;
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

/// Connect to a bookmark using secrets from the OS keychain and `known_hosts` store.
pub async fn connect_and_list(
    bookmark: Bookmark,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<ConnectedSession> {
    let secret = lookup_connect_secret(&bookmark)?;
    let fs = connect(&bookmark, secret.as_ref(), host_keys).await?;
    let home = match &bookmark.initial_path {
        Some(raw) if !raw.trim().is_empty() => RemotePath::parse(raw)?,
        _ => fs.home_dir().await.unwrap_or_else(|_| RemotePath::root()),
    };
    let entries = fs.list(&home).await?;
    Ok(ConnectedSession {
        bookmark,
        fs,
        home,
        entries,
    })
}

/// Test a bookmark connection and close immediately after listing home/root.
pub async fn test_connection(
    bookmark: Bookmark,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<usize> {
    let session = connect_and_list(bookmark, host_keys).await?;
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
