//! Outbound limits per provider: the request rate and daily cap ([`ProviderLimiter`]), the
//! budget of one run ([`RunBudget`]), the circuit breaker ([`CircuitBreaker`]) and retry delays
//! ([`backoff`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use ah_domain::ProviderId;
use ah_provider_sdk::{ProviderError, RateLimitPolicy, RequestBudget};
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use std::sync::Arc;
use tokio::time::Instant;

struct LimiterState {
    tokens: f64,
    refilled: Instant,
    day: NaiveDate,
    used_today: u32,
}

/// A provider's outbound budget: a token bucket of `max_requests` per `per`, plus the daily cap.
/// Shared by every run against the provider. Counts reset when the process restarts.
pub struct ProviderLimiter {
    policy: RateLimitPolicy,
    state: tokio::sync::Mutex<LimiterState>,
}

impl ProviderLimiter {
    pub fn new(policy: RateLimitPolicy) -> Self {
        Self {
            policy,
            state: tokio::sync::Mutex::new(LimiterState {
                tokens: f64::from(policy.max_requests),
                refilled: Instant::now(),
                day: Utc::now().date_naive(),
                used_today: 0,
            }),
        }
    }

    pub fn policy(&self) -> RateLimitPolicy {
        self.policy
    }

    /// Waits for a request slot. Fails with `RateLimited` until midnight UTC once the daily cap
    /// is used up.
    pub async fn acquire(&self) -> Result<(), ProviderError> {
        let capacity = f64::from(self.policy.max_requests.max(1));
        let per_second = capacity / self.policy.per.as_secs_f64().max(0.001);
        loop {
            let wait = {
                let mut state = self.state.lock().await;
                let now = Utc::now();
                let today = now.date_naive();
                if state.day != today {
                    state.day = today;
                    state.used_today = 0;
                }
                if let Some(cap) = self.policy.daily_cap {
                    if state.used_today >= cap {
                        let midnight = (today + TimeDelta::days(1))
                            .and_hms_opt(0, 0, 0)
                            .map(|time| time.and_utc())
                            .unwrap_or(now);
                        return Err(ProviderError::RateLimited {
                            retry_after: (midnight - now).to_std().ok(),
                        });
                    }
                }
                let instant = Instant::now();
                let elapsed = instant.duration_since(state.refilled).as_secs_f64();
                state.tokens = (state.tokens + elapsed * per_second).min(capacity);
                state.refilled = instant;
                if state.tokens >= 1.0 {
                    state.tokens -= 1.0;
                    state.used_today += 1;
                    return Ok(());
                }
                Duration::from_secs_f64((1.0 - state.tokens) / per_second)
            };
            tokio::time::sleep(wait).await;
        }
    }
}

/// The budget of one synchronization run: the provider's limiter, if it has one, and a count of
/// the requests sent (`api_calls` in the run's history).
pub struct RunBudget {
    limiter: Option<Arc<ProviderLimiter>>,
    calls: AtomicU32,
}

impl RunBudget {
    pub fn new(limiter: Option<Arc<ProviderLimiter>>) -> Self {
        Self {
            limiter,
            calls: AtomicU32::new(0),
        }
    }

    pub fn calls(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl RequestBudget for RunBudget {
    async fn acquire(&self) -> Result<(), ProviderError> {
        if let Some(limiter) = &self.limiter {
            limiter.acquire().await?;
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Consecutive failures of a provider, and until when its circuit is open.
type BreakerState = HashMap<ProviderId, (u32, Option<DateTime<Utc>>)>;

/// Stops calling a provider after repeated transient failures, so a provider outage does not
/// burn retries; other providers keep syncing.
pub struct CircuitBreaker {
    threshold: u32,
    cooldown: TimeDelta,
    state: Mutex<BreakerState>,
}

impl CircuitBreaker {
    pub fn new(threshold: u32, cooldown: TimeDelta) -> Self {
        Self {
            threshold: threshold.max(1),
            cooldown,
            state: Mutex::new(HashMap::new()),
        }
    }

    /// Until when calls to `provider` are suspended, if they are.
    pub fn open_until(&self, provider: &ProviderId, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let state = self.state.lock().expect("breaker lock");
        state
            .get(provider)
            .and_then(|(_, until)| *until)
            .filter(|until| *until > now)
    }

    /// Forgets every failure (tests).
    #[cfg(test)]
    pub fn reset(&self) {
        self.state.lock().expect("breaker lock").clear();
    }

    pub fn record_success(&self, provider: &ProviderId) {
        self.state.lock().expect("breaker lock").remove(provider);
    }

    /// Counts a transient failure. Opens the circuit at the threshold; after the cooldown, one
    /// more failure opens it again.
    pub fn record_failure(&self, provider: &ProviderId, now: DateTime<Utc>) {
        let mut state = self.state.lock().expect("breaker lock");
        let entry = state.entry(provider.clone()).or_insert((0, None));
        entry.0 += 1;
        if entry.0 >= self.threshold {
            entry.1 = Some(now + self.cooldown);
            tracing::warn!(provider = %provider, "provider calls suspended after repeated failures");
        }
    }
}

/// Delay before retry `attempt` (1-based): exponential backoff with full jitter,
/// `random(0, min(cap, base * 2^(attempt-1)))`, never shorter than the provider's `Retry-After`
/// nor than one second. `random` is in `[0, 1)`.
pub fn backoff(
    attempt: u32,
    base: Duration,
    cap: Duration,
    retry_after: Option<Duration>,
    random: f64,
) -> Duration {
    let exponent = attempt.saturating_sub(1).min(20);
    let ceiling = base.saturating_mul(1 << exponent).min(cap);
    let jittered = ceiling.mul_f64(random.clamp(0.0, 1.0));
    jittered
        .max(retry_after.unwrap_or_default())
        .max(Duration::from_secs(1))
}

/// A random fraction in `[0, 1)` from the operating system.
pub fn random_fraction() -> f64 {
    use rand_core::{OsRng, RngCore};
    (OsRng.next_u64() >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steam() -> ProviderId {
        ProviderId::new("steam").unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn paces_requests_to_the_provider_rate() {
        let limiter = ProviderLimiter::new(RateLimitPolicy::per_second(1));
        let start = Instant::now();
        for _ in 0..4 {
            limiter.acquire().await.unwrap();
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed >= Duration::from_secs(3) && elapsed < Duration::from_millis(3100),
            "{elapsed:?}"
        );
    }

    #[tokio::test]
    async fn stops_at_the_daily_cap_until_midnight() {
        let limiter = ProviderLimiter::new(RateLimitPolicy::per_second(100).with_daily_cap(2));
        limiter.acquire().await.unwrap();
        limiter.acquire().await.unwrap();
        let Err(ProviderError::RateLimited {
            retry_after: Some(wait),
        }) = limiter.acquire().await
        else {
            panic!("the third request exceeds the cap");
        };
        assert!(wait <= Duration::from_secs(24 * 60 * 60));
    }

    #[tokio::test]
    async fn counts_the_calls_of_a_run() {
        let budget = RunBudget::new(None);
        budget.acquire().await.unwrap();
        budget.acquire().await.unwrap();
        assert_eq!(budget.calls(), 2);
    }

    #[test]
    fn opens_after_repeated_failures_and_closes_on_success() {
        let breaker = CircuitBreaker::new(3, TimeDelta::minutes(5));
        let now = Utc::now();
        breaker.record_failure(&steam(), now);
        breaker.record_failure(&steam(), now);
        assert_eq!(breaker.open_until(&steam(), now), None);
        breaker.record_failure(&steam(), now);
        assert_eq!(
            breaker.open_until(&steam(), now),
            Some(now + TimeDelta::minutes(5))
        );
        assert_eq!(
            breaker.open_until(&steam(), now + TimeDelta::minutes(6)),
            None,
            "half open"
        );

        breaker.record_failure(&steam(), now + TimeDelta::minutes(6));
        assert!(
            breaker
                .open_until(&steam(), now + TimeDelta::minutes(6))
                .is_some()
        );
        breaker.record_success(&steam());
        assert_eq!(
            breaker.open_until(&steam(), now + TimeDelta::minutes(6)),
            None
        );
    }

    #[test]
    fn backs_off_exponentially_with_jitter_and_honours_retry_after() {
        let base = Duration::from_secs(30);
        let cap = Duration::from_secs(3600);
        assert_eq!(
            backoff(1, base, cap, None, 0.999_999),
            Duration::from_secs(30).mul_f64(0.999_999)
        );
        assert_eq!(backoff(3, base, cap, None, 0.5), Duration::from_secs(60));
        assert_eq!(
            backoff(12, base, cap, None, 0.5),
            Duration::from_secs(1800),
            "capped"
        );
        assert_eq!(
            backoff(1, base, cap, None, 0.0),
            Duration::from_secs(1),
            "at least a second"
        );
        assert_eq!(
            backoff(1, base, cap, Some(Duration::from_secs(120)), 0.1),
            Duration::from_secs(120),
            "never earlier than the provider asked"
        );
        let random = random_fraction();
        assert!((0.0..1.0).contains(&random));
    }
}
