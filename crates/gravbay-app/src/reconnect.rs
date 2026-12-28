//! Shared automatic reconnection helpers (up to 3 attempts) for dropped sessions.

use std::sync::Arc;
use std::time::Duration;

use gravbay_core::{Bookmark, CoreError, CoreResult, HostKeyStore, RemoteFs};
use gravbay_transfer::ReconnectFactory;
use tokio::sync::Mutex;

use crate::ops::connect_bookmark_with_chain;

/// Maximum automatic reconnect attempts after a session drops.
pub(crate) const MAX_RECONNECT_ATTEMPTS: usize = 3;

const BASE_BACKOFF: Duration = Duration::from_millis(500);

/// Open a fresh remote session for `bookmark` using its `ProxyJump` chain, `GBE1` encryption, and OS keychain credentials.
pub(crate) async fn reconnect_session(
    bookmark: &Bookmark,
    jump_chain: &[Bookmark],
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    connect_bookmark_with_chain(bookmark, jump_chain, host_keys).await
}

/// Build a [`ReconnectFactory`] consumed by the background transfer queue on transient drops.
pub(crate) fn make_reconnect_factory(
    bookmark: Bookmark,
    jump_chain: Vec<Bookmark>,
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> ReconnectFactory {
    Arc::new(move || {
        let bm = bookmark.clone();
        let jc = jump_chain.clone();
        let hk = Arc::clone(&host_keys);
        Box::pin(async move { reconnect_session(&bm, &jc, hk).await.ok() })
    })
}

/// Execute `op` against `fs`, automatically reconnecting up to 3× on transient drops.
///
/// Returns the operation result alongside a replacement session if a reconnect succeeded.
pub(crate) async fn run_with_reconnect<T, F, Fut>(
    initial_fs: Arc<dyn RemoteFs>,
    bookmark: Option<Bookmark>,
    jump_chain: Vec<Bookmark>,
    host_keys: Arc<Mutex<HostKeyStore>>,
    mut op: F,
) -> (CoreResult<T>, Option<Arc<dyn RemoteFs>>)
where
    F: FnMut(Arc<dyn RemoteFs>) -> Fut,
    Fut: std::future::Future<Output = CoreResult<T>>,
{
    let mut fs = initial_fs;
    let mut swapped: Option<Arc<dyn RemoteFs>> = None;
    let mut reconnects = 0;

    loop {
        let pre_dead = !fs.is_connected();
        let res = if pre_dead {
            Err(CoreError::Connection {
                message: "session disconnected".to_string(),
            })
        } else {
            op(Arc::clone(&fs)).await
        };

        match res {
            Ok(val) => return (Ok(val), swapped),
            Err(err) if err.is_transient() && reconnects < MAX_RECONNECT_ATTEMPTS => {
                let Some(bm) = bookmark.as_ref() else {
                    return (Err(err), swapped);
                };
                if reconnects > 0 {
                    let delay = BASE_BACKOFF.saturating_mul(1_u32 << (reconnects - 1).min(4));
                    tokio::time::sleep(delay).await;
                }
                reconnects += 1;
                match reconnect_session(bm, &jump_chain, Arc::clone(&host_keys)).await {
                    Ok(fresh) => {
                        fs = Arc::clone(&fresh);
                        swapped = Some(fresh);
                    }
                    Err(reconn_err) if !reconn_err.is_transient() => {
                        return (Err(reconn_err), swapped);
                    }
                    Err(_) if reconnects >= MAX_RECONNECT_ATTEMPTS => {
                        return (Err(err), swapped);
                    }
                    Err(_) => continue,
                }
            }
            Err(err) => return (Err(err), swapped),
        }
    }
}
