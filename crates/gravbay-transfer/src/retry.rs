//! Exponential backoff retry policy for transient transfer failures.

use std::time::Duration;

/// Retry configuration applied to transient network or server errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Maximum retry attempts before marking a job failed.
    pub max_attempts: u32,
    /// Initial delay after the first failure.
    pub base_delay: Duration,
    /// Upper bound for computed backoff delay.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 4,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// Return the backoff delay for `attempt` (1-indexed), or `None` when exhausted.
    #[must_use]
    pub fn next_delay(self, attempt: u32) -> Option<Duration> {
        if attempt == 0 || attempt > self.max_attempts {
            return None;
        }
        let exponent = attempt.saturating_sub(1).min(10);
        let factor = 1_u32 << exponent;
        let delay = self.base_delay.saturating_mul(factor);
        Some(delay.min(self.max_delay))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::RetryPolicy;

    #[test]
    fn backoff_doubles_and_caps_at_max_delay() {
        let policy = RetryPolicy {
            max_attempts: 5,
            base_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(10),
        };
        assert_eq!(policy.next_delay(0), None);
        assert_eq!(policy.next_delay(1), Some(Duration::from_secs(2)));
        assert_eq!(policy.next_delay(2), Some(Duration::from_secs(4)));
        assert_eq!(policy.next_delay(3), Some(Duration::from_secs(8)));
        assert_eq!(policy.next_delay(4), Some(Duration::from_secs(10)));
        assert_eq!(policy.next_delay(6), None);
    }
}
