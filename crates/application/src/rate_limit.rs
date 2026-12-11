//! In-memory token-bucket rate limiting, keyed by an arbitrary string (client IP, email…).
//!
//! Buckets live in memory: limits reset when the API restarts, which is acceptable for slowing
//! down password guessing on a self-hosted instance. Time is passed in, so behaviour is
//! deterministic in tests.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

/// Outcome of a rate-limit check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateDecision {
    Allowed,
    /// Try again after this delay.
    Limited {
        retry_after: Duration,
    },
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated_at: DateTime<Utc>,
}

/// A token bucket per key: `capacity` attempts, refilled linearly over `period`.
#[derive(Debug)]
pub struct RateLimiter {
    capacity: f64,
    refill_per_second: f64,
    max_keys: usize,
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    /// Allows bursts of `capacity` attempts, refilled at `capacity` per `period`.
    pub fn new(capacity: u32, period: Duration) -> Self {
        let capacity = f64::from(capacity.max(1));
        Self {
            capacity,
            refill_per_second: capacity / period.as_secs_f64().max(1.0),
            max_keys: 10_000,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    fn refilled(&self, bucket: Bucket, now: DateTime<Utc>) -> f64 {
        let elapsed = (now - bucket.updated_at)
            .to_std()
            .map_or(0.0, |elapsed| elapsed.as_secs_f64());
        (bucket.tokens + elapsed * self.refill_per_second).min(self.capacity)
    }

    /// Spends one attempt for `key`, if any is left.
    pub fn check(&self, key: &str, now: DateTime<Utc>) -> RateDecision {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if buckets.len() >= self.max_keys && !buckets.contains_key(key) {
            // Forget keys whose bucket is full again; they carry no information.
            let full: Vec<String> = buckets
                .iter()
                .filter(|(_, bucket)| self.refilled(**bucket, now) >= self.capacity)
                .map(|(key, _)| key.clone())
                .collect();
            for key in full {
                buckets.remove(&key);
            }
        }

        let bucket = buckets.entry(key.to_owned()).or_insert(Bucket {
            tokens: self.capacity,
            updated_at: now,
        });
        let tokens = self.refilled(*bucket, now);
        if tokens >= 1.0 {
            *bucket = Bucket {
                tokens: tokens - 1.0,
                updated_at: now,
            };
            RateDecision::Allowed
        } else {
            *bucket = Bucket {
                tokens,
                updated_at: now,
            };
            let wait = (1.0 - tokens) / self.refill_per_second;
            RateDecision::Limited {
                retry_after: Duration::from_secs_f64(wait.ceil().max(1.0)),
            }
        }
    }

    /// Restores the full allowance of `key` (for example after a successful sign-in).
    pub fn reset(&self, key: &str) {
        self.buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(key);
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone};

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, 12, 0, 0).unwrap() + TimeDelta::seconds(seconds)
    }

    #[test]
    fn allows_a_burst_then_limits() {
        let limiter = RateLimiter::new(3, Duration::from_secs(60));
        for _ in 0..3 {
            assert_eq!(limiter.check("ip", at(0)), RateDecision::Allowed);
        }
        assert_eq!(
            limiter.check("ip", at(0)),
            RateDecision::Limited {
                retry_after: Duration::from_secs(20)
            }
        );
    }

    #[test]
    fn refills_over_time() {
        let limiter = RateLimiter::new(3, Duration::from_secs(60));
        for _ in 0..3 {
            limiter.check("ip", at(0));
        }
        assert!(matches!(
            limiter.check("ip", at(10)),
            RateDecision::Limited { .. }
        ));
        assert_eq!(limiter.check("ip", at(21)), RateDecision::Allowed);
    }

    #[test]
    fn keys_are_independent_and_can_be_reset() {
        let limiter = RateLimiter::new(1, Duration::from_secs(60));
        assert_eq!(limiter.check("a", at(0)), RateDecision::Allowed);
        assert_eq!(limiter.check("b", at(0)), RateDecision::Allowed);
        assert!(matches!(
            limiter.check("a", at(0)),
            RateDecision::Limited { .. }
        ));
        limiter.reset("a");
        assert_eq!(limiter.check("a", at(0)), RateDecision::Allowed);
    }
}
