//! Outbound request budget, enforced by the core.

use async_trait::async_trait;

use crate::error::ProviderError;

/// Permission to send requests to a provider. Adapters call [`RequestBudget::acquire`] before
/// every HTTP request; the core decides how fast (the provider's rate limit) and how much (its
/// daily cap), and counts the calls of a synchronization.
#[async_trait]
pub trait RequestBudget: Send + Sync {
    /// Waits until one more request may be sent. Fails with `RateLimited` when the budget is
    /// exhausted for a while (for example until a daily cap resets).
    async fn acquire(&self) -> Result<(), ProviderError>;
}

/// No limit: for tests and for one-off calls outside synchronization.
#[derive(Debug, Default, Clone, Copy)]
pub struct Unlimited;

#[async_trait]
impl RequestBudget for Unlimited {
    async fn acquire(&self) -> Result<(), ProviderError> {
        Ok(())
    }
}
