//! Shared token-bucket bandwidth limiter for concurrent transfers.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Minimum sleep granularity to avoid busy-spinning on tiny chunks.
const MIN_SLEEP: Duration = Duration::from_millis(2);
/// Maximum burst capacity relative to 1 second of allowed throughput.
const BURST_WINDOW_SECS: f64 = 0.25;

#[derive(Debug)]
struct Bucket {
    /// Bytes per second (`0` = unlimited).
    rate_bps: u64,
    tokens: f64,
    last: Instant,
}

/// Thread-safe, dynamically configurable byte-rate limiter shared by all workers.
#[derive(Clone, Debug)]
pub struct BandwidthLimiter {
    inner: Arc<Mutex<Bucket>>,
}

impl Default for BandwidthLimiter {
    fn default() -> Self {
        Self::new(None)
    }
}

impl BandwidthLimiter {
    /// Create a limiter capped at `limit_kbps` KiB/s (`None` or `Some(0)` = unlimited).
    #[must_use]
    pub fn new(limit_kbps: Option<u64>) -> Self {
        let rate_bps = kbps_to_bps(limit_kbps);
        Self {
            inner: Arc::new(Mutex::new(Bucket {
                rate_bps,
                tokens: burst_cap(rate_bps),
                last: Instant::now(),
            })),
        }
    }

    /// Update the global speed cap at runtime (`None` or `Some(0)` = unlimited).
    pub fn set_limit_kbps(&self, limit_kbps: Option<u64>) {
        if let Ok(mut b) = self.inner.lock() {
            let next = kbps_to_bps(limit_kbps);
            b.rate_bps = next;
            b.tokens = burst_cap(next);
            b.last = Instant::now();
        }
    }

    /// Read the active limit in KiB/s (`None` when unlimited).
    #[must_use]
    pub fn limit_kbps(&self) -> Option<u64> {
        let b = self.inner.lock().ok()?;
        (b.rate_bps > 0).then_some(b.rate_bps / 1024)
    }

    /// Acquire permission to transfer `bytes`, sleeping when the bucket is depleted.
    pub async fn acquire(&self, bytes: usize) {
        if bytes == 0 {
            return;
        }
        let mut remaining = bytes as f64;
        loop {
            let wait = {
                let Ok(mut b) = self.inner.lock() else {
                    return;
                };
                if b.rate_bps == 0 {
                    return;
                }
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(b.last).as_secs_f64();
                b.last = now;
                let cap = burst_cap(b.rate_bps);
                b.tokens = (b.tokens + elapsed * b.rate_bps as f64).min(cap);
                let take = remaining.min(cap);
                if b.tokens >= take {
                    b.tokens -= take;
                    remaining -= take;
                    if remaining <= 0.0 {
                        return;
                    }
                    continue;
                }
                let deficit = take - b.tokens;
                Duration::from_secs_f64((deficit / b.rate_bps as f64).max(0.0)).max(MIN_SLEEP)
            };
            tokio::time::sleep(wait).await;
        }
    }
}

fn kbps_to_bps(limit_kbps: Option<u64>) -> u64 {
    limit_kbps.unwrap_or(0).saturating_mul(1024)
}

fn burst_cap(rate_bps: u64) -> f64 {
    if rate_bps == 0 {
        0.0
    } else {
        (rate_bps as f64 * BURST_WINDOW_SECS).max(16_384.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unlimited_returns_immediately() {
        let limiter = BandwidthLimiter::new(None);
        assert_eq!(limiter.limit_kbps(), None);
        let start = Instant::now();
        limiter.acquire(512 * 1024).await;
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[tokio::test]
    async fn runtime_update_toggles_limit() {
        let limiter = BandwidthLimiter::new(Some(1024));
        assert_eq!(limiter.limit_kbps(), Some(1024));
        limiter.set_limit_kbps(Some(0));
        assert_eq!(limiter.limit_kbps(), None);
        limiter.set_limit_kbps(Some(512));
        assert_eq!(limiter.limit_kbps(), Some(512));
    }
}
