//! Bridge hosting a dedicated `tokio` runtime for background I/O.

use std::sync::Arc;

use anyhow::Result;
use tokio::runtime::{Builder, Handle, Runtime};

/// Shared handle keeping the background `tokio` runtime alive for the app lifetime.
#[derive(Clone)]
pub struct TokioRuntime {
    _runtime: Arc<Runtime>,
    handle: Handle,
}

impl TokioRuntime {
    /// Start a multi-threaded `tokio` runtime dedicated to network and disk I/O.
    pub fn start() -> Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("gravbay-io")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        Ok(Self {
            _runtime: Arc::new(runtime),
            handle,
        })
    }

    /// Return a handle for spawning background I/O tasks without blocking GPUI.
    #[allow(dead_code)]
    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}
