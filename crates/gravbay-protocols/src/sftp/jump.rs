//! SSH Bastion / `ProxyJump` tunneling via `direct-tcpip` channel (`N10`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use gravbay_core::{Bookmark, CoreError, CoreResult, HostKeyStore, SecretString};
use russh::client::{self, Handle};
use tokio::sync::Mutex;

use super::auth::{authenticate, SftpHandler};

/// Open an SSH target session routed through an intermediate bastion SSH bookmark (`ProxyJump`).
pub async fn connect_via_jump(
    target: &Bookmark,
    target_secret: Option<&SecretString>,
    jump: &Bookmark,
    jump_secret: Option<&SecretString>,
    host_keys: Arc<Mutex<HostKeyStore>>,
    ssh_config: Arc<client::Config>,
    connect_timeout: Duration,
) -> CoreResult<Handle<SftpHandler>> {
    let jump_err = Arc::new(Mutex::new(None));
    let jump_alive = Arc::new(AtomicBool::new(true));
    let jump_handler = SftpHandler::new(
        jump.host.clone(),
        jump.port,
        Arc::clone(&host_keys),
        Arc::clone(&jump_err),
        jump_alive,
    );
    let mut jump_ssh = tokio::time::timeout(
        connect_timeout,
        client::connect(Arc::clone(&ssh_config), (jump.host.as_str(), jump.port), jump_handler),
    )
    .await
    .map_err(|_| CoreError::Timeout {
        operation: format!("connect jump host {}:{}", jump.host, jump.port),
    })?
    .map_err(|err| {
        jump_err
            .try_lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_else(|| CoreError::Connection {
                message: format!("jump host connect failed: {err}"),
            })
    })?;

    authenticate(&mut jump_ssh, jump, jump_secret).await?;

    let forward = jump_ssh
        .channel_open_direct_tcpip(
            target.host.as_str(),
            u32::from(target.port),
            "127.0.0.1",
            0,
        )
        .await
        .map_err(|err| CoreError::Connection {
            message: format!(
                "ProxyJump forward to {}:{} failed: {err}",
                target.host, target.port
            ),
        })?;

    let tgt_err = Arc::new(Mutex::new(None));
    let tgt_alive = Arc::new(AtomicBool::new(true));
    let tgt_handler = SftpHandler::new(
        target.host.clone(),
        target.port,
        host_keys,
        Arc::clone(&tgt_err),
        tgt_alive,
    );
    let mut target_ssh = tokio::time::timeout(
        connect_timeout,
        client::connect_stream(ssh_config, forward.into_stream(), tgt_handler),
    )
    .await
    .map_err(|_| CoreError::Timeout {
        operation: format!("connect target {}:{} via jump", target.host, target.port),
    })?
    .map_err(|err| {
        tgt_err
            .try_lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_else(|| CoreError::Connection {
                message: format!("target connect via jump failed: {err}"),
            })
    })?;

    authenticate(&mut target_ssh, target, target_secret).await?;
    Ok(target_ssh)
}
