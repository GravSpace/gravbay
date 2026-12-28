//! SSH Bastion / `ProxyJump` tunneling via `direct-tcpip` channel (`N10`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use gravbay_core::{Bookmark, CoreError, CoreResult, HostKeyStore, SecretString};
use russh::client::{self, Handle};
use tokio::sync::Mutex;

use super::auth::{authenticate, SftpHandler};

/// Open an SSH target session through an ordered chain of bastion hosts (outermost first).
pub async fn connect_via_jump_chain(
    target: &Bookmark,
    target_secret: Option<&SecretString>,
    hops: &[(&Bookmark, Option<&SecretString>)],
    host_keys: Arc<Mutex<HostKeyStore>>,
    ssh_config: Arc<client::Config>,
    connect_timeout: Duration,
) -> CoreResult<Handle<SftpHandler>> {
    let mut prev: Option<Handle<SftpHandler>> = None;
    for (hop, hop_secret) in hops {
        prev = Some(
            open_ssh_step(
                prev.as_ref(),
                hop,
                *hop_secret,
                Arc::clone(&host_keys),
                Arc::clone(&ssh_config),
                connect_timeout,
            )
            .await?,
        );
    }
    open_ssh_step(
        prev.as_ref(),
        target,
        target_secret,
        host_keys,
        ssh_config,
        connect_timeout,
    )
    .await
}

async fn open_ssh_step(
    via: Option<&Handle<SftpHandler>>,
    node: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<Mutex<HostKeyStore>>,
    ssh_config: Arc<client::Config>,
    connect_timeout: Duration,
) -> CoreResult<Handle<SftpHandler>> {
    let node_err = Arc::new(Mutex::new(None));
    let node_alive = Arc::new(AtomicBool::new(true));
    let handler = SftpHandler::new(
        node.host.clone(),
        node.port,
        host_keys,
        Arc::clone(&node_err),
        node_alive,
    );
    // Note: in `russh 0.65`, dropping an intermediate `Handle` only detaches its JoinHandle
    // without cancelling the bastion session task while `forward.into_stream()` holds a channel.
    let mut handle = if let Some(prev) = via {
        let forward = tokio::time::timeout(
            connect_timeout,
            prev.channel_open_direct_tcpip(node.host.as_str(), u32::from(node.port), "127.0.0.1", 0),
        )
        .await
        .map_err(|_| CoreError::Timeout {
            operation: format!("ProxyJump forward to {}:{}", node.host, node.port),
        })?
        .map_err(|err| CoreError::Connection {
            message: format!(
                "ProxyJump forward to {}:{} failed: {err}",
                node.host, node.port
            ),
        })?;
        tokio::time::timeout(
            connect_timeout,
            client::connect_stream(ssh_config, forward.into_stream(), handler),
        )
        .await
        .map_err(|_| CoreError::Timeout {
            operation: format!("connect {}:{} via jump", node.host, node.port),
        })?
    } else {
        tokio::time::timeout(
            connect_timeout,
            client::connect(ssh_config, (node.host.as_str(), node.port), handler),
        )
        .await
        .map_err(|_| CoreError::Timeout {
            operation: format!("connect jump host {}:{}", node.host, node.port),
        })?
    }
    .map_err(|err| {
        node_err
            .try_lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_else(|| CoreError::Connection {
                message: format!("SSH connect to {}:{} failed: {err}", node.host, node.port),
            })
    })?;

    authenticate(&mut handle, node, secret).await?;
    Ok(handle)
}
