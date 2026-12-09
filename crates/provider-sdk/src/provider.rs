//! The interface every provider adapter implements.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::capability::Capability;
use crate::descriptor::ProviderDescriptor;
use crate::error::ProviderError;
use crate::model::{
    AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkRequest, LinkResponse,
    LinkedAccount, ProviderGameRef, ProviderGameSummary, ProviderHealth, ProviderProfile,
    ProviderUnlockEvent,
};

/// A gaming provider adapter.
///
/// The core calls a method only when the descriptor declares the capability it needs. Adapters
/// must not throttle or retry on their own: the sync engine applies the descriptor's rate limit,
/// retries transient errors with backoff, and isolates one provider's failures from the others.
#[async_trait]
pub trait GamingProvider: Send + Sync + 'static {
    /// Static metadata. Its status must be `Available` or `InDevelopment`.
    fn descriptor(&self) -> &ProviderDescriptor;

    /// Cheap reachability check used by the provider health monitor.
    async fn health_check(&self) -> ProviderHealth;

    /// Starts linking an account: a redirect (OpenID, OAuth) or the input to ask for.
    async fn begin_link(&self, request: LinkRequest) -> Result<LinkChallenge, ProviderError>;

    /// Completes linking: verifies the callback or the input and identifies the account.
    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError>;

    /// Requires [`Capability::Profile`].
    async fn fetch_profile(
        &self,
        account: &AccountContext,
    ) -> Result<ProviderProfile, ProviderError>;

    /// Requires [`Capability::Library`].
    async fn fetch_library(
        &self,
        account: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError>;

    /// Achievement definitions and unlocks for one game. Requires
    /// [`Capability::AchievementSchema`]; unlocks also need [`Capability::AchievementProgress`].
    async fn fetch_game_achievements(
        &self,
        account: &AccountContext,
        game: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError>;

    /// Unlocks since `since`, for incremental sync. Requires [`Capability::RecentUnlocks`].
    async fn fetch_unlocks_since(
        &self,
        _account: &AccountContext,
        _since: DateTime<Utc>,
    ) -> Result<Vec<ProviderUnlockEvent>, ProviderError> {
        Err(ProviderError::Unsupported(Capability::RecentUnlocks))
    }
}
