//! Shared HTTP connection pool for REST/WebDAV backends (`O7`).

use std::sync::OnceLock;
use std::time::Duration;

use gravbay_core::{CoreError, CoreResult};
use reqwest::Client;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const POOL_MAX_IDLE_PER_HOST: usize = 4;
const TCP_KEEPALIVE: Duration = Duration::from_secs(30);
const H2_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);
const H2_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(10);

static SHARED_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();

/// Return the process-wide pooled `reqwest::Client` (cloning only bumps an `Arc`).
pub(crate) fn shared_client() -> CoreResult<Client> {
    let cached = SHARED_CLIENT.get_or_init(|| {
        Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .tcp_keepalive(TCP_KEEPALIVE)
            .pool_idle_timeout(POOL_IDLE_TIMEOUT)
            .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
            .http2_keep_alive_interval(H2_KEEPALIVE_INTERVAL)
            .http2_keep_alive_timeout(H2_KEEPALIVE_TIMEOUT)
            .http2_keep_alive_while_idle(true)
            .build()
            .map_err(|err| format!("failed to initialize HTTP client: {err}"))
    });
    match cached {
        Ok(client) => Ok(client.clone()),
        Err(msg) => Err(CoreError::Connection {
            message: msg.clone(),
        }),
    }
}
