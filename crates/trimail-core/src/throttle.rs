//! Retry policy for Microsoft Graph throttling (HTTP 429, 503, 504).
//!
//! Graph answers `429 Too Many Requests` with a `Retry-After` header in
//! seconds. When the header is missing, Microsoft recommends exponential
//! backoff. This module holds the pure policy and a small async retry loop;
//! the clock is injected so the loop is tested without waiting (ADR 0009).

use std::future::Future;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Longest wait honoured from a `Retry-After` header.
///
/// A broken or hostile value must not freeze TriMail for hours.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

/// When and how often a throttled request is retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total number of attempts, the first one included.
    pub max_attempts: u32,
    /// Backoff before the second attempt when no `Retry-After` is given.
    pub base_delay: Duration,
    /// Upper bound of the exponential backoff.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 6,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// Delay before the next attempt, or `None` when the policy gives up.
    ///
    /// `failures` counts the attempts that already failed (1 after the first
    /// failure). `jitter` is a value in `[0, 1]` that spreads retries so that
    /// several requests do not all come back at the same instant; values
    /// outside that range are clamped.
    #[must_use]
    pub fn delay(
        &self,
        failures: u32,
        retry_after: Option<Duration>,
        jitter: f64,
    ) -> Option<Duration> {
        if failures == 0 || failures >= self.max_attempts {
            return None;
        }
        if let Some(wait) = retry_after {
            return Some(wait.min(MAX_RETRY_AFTER));
        }
        let exponent = (failures - 1).min(20);
        let backoff = self
            .base_delay
            .saturating_mul(1_u32 << exponent)
            .min(self.max_delay);
        // Equal jitter: half fixed, half random, so the wait never collapses
        // to zero but retries still spread out.
        let half = backoff / 2;
        let jitter = if jitter.is_nan() {
            0.0
        } else {
            jitter.clamp(0.0, 1.0)
        };
        Some(half + half.mul_f64(jitter))
    }
}

/// Whether an HTTP status means "slow down and try again".
#[must_use]
pub fn is_retryable(status: u16) -> bool {
    matches!(status, 429 | 503 | 504)
}

/// Parses a `Retry-After` header given in whole seconds.
///
/// Graph sends seconds. The HTTP-date form is not used by Graph and is
/// ignored, which falls back to exponential backoff.
#[must_use]
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: u64 = value.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

/// A jitter value in `[0, 1)` taken from the clock.
///
/// Good enough to spread retries; it is not used for anything secret.
#[must_use]
pub fn clock_jitter() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    f64::from(nanos % 1000) / 1000.0
}

/// Something that can wait. Real code uses [`TokioSleeper`].
pub trait Sleeper {
    /// Waits for `duration`.
    fn sleep(&self, duration: Duration) -> impl Future<Output = ()>;
}

/// Sleeps with the Tokio timer.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    fn sleep(&self, duration: Duration) -> impl Future<Output = ()> {
        tokio::time::sleep(duration)
    }
}

/// How one attempt failed.
#[derive(Debug)]
pub enum Failure<E> {
    /// Throttled or temporarily unavailable: worth retrying.
    Throttled {
        /// Parsed `Retry-After`, when the server sent one.
        retry_after: Option<Duration>,
    },
    /// Any other error: retrying will not help.
    Fatal(E),
}

/// Why [`run_with_retry`] stopped without a result.
#[derive(Debug, PartialEq, Eq)]
pub enum RetryError<E> {
    /// Still throttled after every attempt allowed by the policy.
    GaveUp {
        /// Number of attempts made.
        attempts: u32,
    },
    /// The operation failed in a way retrying cannot fix.
    Fatal(E),
}

/// Runs `operation` until it succeeds, fails for good, or the policy gives up.
///
/// # Errors
///
/// [`RetryError::Fatal`] for a non-retryable failure, [`RetryError::GaveUp`]
/// when every attempt was throttled.
pub async fn run_with_retry<T, E, Op, Fut, S, J>(
    policy: &RetryPolicy,
    sleeper: &S,
    mut jitter: J,
    mut operation: Op,
) -> Result<T, RetryError<E>>
where
    Op: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Failure<E>>>,
    S: Sleeper,
    J: FnMut() -> f64,
{
    let mut failures = 0_u32;
    loop {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(Failure::Fatal(err)) => return Err(RetryError::Fatal(err)),
            Err(Failure::Throttled { retry_after }) => {
                failures = failures.saturating_add(1);
                match policy.delay(failures, retry_after, jitter()) {
                    Some(wait) => sleeper.sleep(wait).await,
                    None => return Err(RetryError::GaveUp { attempts: failures }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct RecordingSleeper(RefCell<Vec<Duration>>);

    impl Sleeper for RecordingSleeper {
        fn sleep(&self, duration: Duration) -> impl Future<Output = ()> {
            self.0.borrow_mut().push(duration);
            std::future::ready(())
        }
    }

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn retry_after_is_honoured_and_capped() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.delay(1, Some(secs(7)), 0.9), Some(secs(7)));
        assert_eq!(
            policy.delay(1, Some(secs(86_400)), 0.0),
            Some(MAX_RETRY_AFTER)
        );
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        let policy = RetryPolicy {
            max_attempts: 20,
            ..RetryPolicy::default()
        };
        // Full jitter gives the whole backoff.
        assert_eq!(policy.delay(1, None, 1.0), Some(secs(1)));
        assert_eq!(policy.delay(2, None, 1.0), Some(secs(2)));
        assert_eq!(policy.delay(3, None, 1.0), Some(secs(4)));
        assert_eq!(policy.delay(15, None, 1.0), Some(secs(60)));
        // No jitter gives half of it, never zero.
        assert_eq!(policy.delay(3, None, 0.0), Some(secs(2)));
    }

    #[test]
    fn out_of_range_jitter_is_clamped() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.delay(2, None, 9.0), Some(secs(2)));
        assert_eq!(policy.delay(2, None, -3.0), Some(secs(1)));
        assert_eq!(policy.delay(2, None, f64::NAN), Some(secs(1)));
    }

    #[test]
    fn policy_gives_up_after_max_attempts() {
        let policy = RetryPolicy::default();
        assert!(policy.delay(5, None, 0.5).is_some());
        assert_eq!(policy.delay(6, None, 0.5), None);
        assert_eq!(policy.delay(0, None, 0.5), None);
    }

    #[test]
    fn retryable_statuses() {
        for status in [429, 503, 504] {
            assert!(is_retryable(status), "{status}");
        }
        for status in [200, 400, 401, 404, 500] {
            assert!(!is_retryable(status), "{status}");
        }
    }

    #[test]
    fn retry_after_parsing() {
        assert_eq!(parse_retry_after(" 12 "), Some(secs(12)));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after("-1"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn clock_jitter_is_in_range() {
        let value = clock_jitter();
        assert!((0.0..1.0).contains(&value));
    }

    #[tokio::test]
    async fn retries_until_success() {
        let sleeper = RecordingSleeper::default();
        let mut calls = 0;
        let result: Result<&str, RetryError<()>> = run_with_retry(
            &RetryPolicy::default(),
            &sleeper,
            || 1.0,
            || {
                calls += 1;
                let outcome = if calls < 3 {
                    Err(Failure::Throttled {
                        retry_after: (calls == 1).then_some(secs(5)),
                    })
                } else {
                    Ok("done")
                };
                std::future::ready(outcome)
            },
        )
        .await;
        assert_eq!(result, Ok("done"));
        assert_eq!(calls, 3);
        assert_eq!(*sleeper.0.borrow(), vec![secs(5), secs(2)]);
    }

    #[tokio::test]
    async fn fatal_errors_are_not_retried() {
        let sleeper = RecordingSleeper::default();
        let mut calls = 0;
        let result: Result<(), RetryError<u16>> = run_with_retry(
            &RetryPolicy::default(),
            &sleeper,
            || 0.0,
            || {
                calls += 1;
                std::future::ready(Err(Failure::Fatal(404)))
            },
        )
        .await;
        assert_eq!(result, Err(RetryError::Fatal(404)));
        assert_eq!(calls, 1);
        assert!(sleeper.0.borrow().is_empty());
    }

    #[tokio::test]
    async fn gives_up_when_always_throttled() {
        let sleeper = RecordingSleeper::default();
        let policy = RetryPolicy {
            max_attempts: 3,
            ..RetryPolicy::default()
        };
        let result: Result<(), RetryError<()>> = run_with_retry(
            &policy,
            &sleeper,
            || 0.0,
            || std::future::ready(Err(Failure::Throttled { retry_after: None })),
        )
        .await;
        assert_eq!(result, Err(RetryError::GaveUp { attempts: 3 }));
        assert_eq!(sleeper.0.borrow().len(), 2);
    }
}
