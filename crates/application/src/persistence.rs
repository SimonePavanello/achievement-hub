//! Persistence ports: what the use cases need from storage.
//!
//! The infrastructure layer implements these traits with PostgreSQL. Use cases depend only on the
//! traits, so they can be tested with in-memory fakes.

use ah_domain::{
    AchievementRecord, AuditEvent, EmailAddress, GameProgressRecord, GamingAccount,
    GamingAccountId, LinkAttemptId, ProviderGame, ProviderGameId, ProviderId, Session, SessionId,
    SyncJobId, SyncRun, SyncTrigger, UnlockRecord, User, UserId,
};
use std::time::Duration;

use ah_provider_sdk::RateLimitPolicy;
use ah_provider_sdk::model::{GameAchievementsSnapshot, ProviderGameSummary};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use url::Url;

use crate::secrets::EncryptedSecret;

/// Storage failures, classified so callers can react without knowing the database.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RepositoryError {
    /// The row to update or delete does not exist.
    #[error("not found")]
    NotFound,
    /// A uniqueness rule was violated. Carries the constraint name, for example
    /// `uq_users_email`.
    #[error("conflicts with existing data ({0})")]
    Conflict(String),
    /// A stored value could not be read back into the domain (corrupted or unexpected data).
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    /// The input breaks a storage rule (for example an unlock of an unknown achievement).
    #[error("invalid input: {0}")]
    Invalid(String),
    /// The database could not be reached or failed. The message is sanitized.
    #[error("storage unavailable: {0}")]
    Unavailable(String),
}

/// AchievementHub users.
#[async_trait]
pub trait UserRepository: Send + Sync {
    /// Inserts a new user with its password hash (PHC string), if it has one.
    /// `Conflict("uq_users_email")` if the email (case-insensitively) exists.
    async fn insert(&self, user: &User, password_hash: Option<&str>)
    -> Result<(), RepositoryError>;

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError>;

    /// Case-insensitive lookup.
    async fn find_by_email(&self, email: &EmailAddress) -> Result<Option<User>, RepositoryError>;

    /// The user and their password hash, for signing in. Case-insensitive.
    async fn find_for_login(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<(User, Option<String>)>, RepositoryError>;

    /// Number of users, used to detect the first run of an instance.
    async fn count(&self) -> Result<u64, RepositoryError>;
}

/// Signed-in sessions. Only a hash of the session token is stored.
#[async_trait]
pub trait SessionRepository: Send + Sync {
    async fn insert(&self, session: &Session, token_hash: &[u8]) -> Result<(), RepositoryError>;

    async fn find_by_token_hash(
        &self,
        token_hash: &[u8],
    ) -> Result<Option<Session>, RepositoryError>;

    /// Records activity on the session.
    async fn touch(&self, id: SessionId, now: DateTime<Utc>) -> Result<(), RepositoryError>;

    async fn delete(&self, id: SessionId) -> Result<(), RepositoryError>;

    /// Deletes sessions past their absolute expiry or idle since before `idle_cutoff`.
    async fn delete_expired(
        &self,
        now: DateTime<Utc>,
        idle_cutoff: DateTime<Utc>,
    ) -> Result<u64, RepositoryError>;
}

/// The audit log.
#[async_trait]
pub trait AuditLog: Send + Sync {
    async fn record(&self, event: &AuditEvent) -> Result<(), RepositoryError>;

    /// The latest events, newest first.
    async fn recent(&self, limit: u32) -> Result<Vec<AuditEvent>, RepositoryError>;
}

/// A pending account link: the round trip through the provider's sign-in page. Only the hash of
/// its single-use state is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkAttempt {
    pub id: LinkAttemptId,
    pub user_id: UserId,
    pub provider: ProviderId,
    /// Where the provider sends the browser back (without the state).
    pub callback_url: Url,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Pending account links.
#[async_trait]
pub trait LinkAttemptRepository: Send + Sync {
    async fn insert(&self, attempt: &LinkAttempt, state_hash: &[u8])
    -> Result<(), RepositoryError>;

    /// Removes and returns the attempt with this state hash, if `user` started it for
    /// `provider`. An attempt can be taken once.
    async fn take(
        &self,
        user: UserId,
        provider: &ProviderId,
        state_hash: &[u8],
    ) -> Result<Option<LinkAttempt>, RepositoryError>;

    /// Deletes attempts that expired before `now`. Returns how many.
    async fn delete_expired(&self, now: DateTime<Utc>) -> Result<u64, RepositoryError>;
}

/// Gaming accounts linked by users.
#[async_trait]
pub trait GamingAccountRepository: Send + Sync {
    /// Inserts a newly linked account. `Conflict("uq_gaming_accounts_link")` if the user already
    /// linked this provider account.
    async fn insert(&self, account: &GamingAccount) -> Result<(), RepositoryError>;

    async fn find_by_id(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<GamingAccount>, RepositoryError>;

    /// The user's accounts, oldest link first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<GamingAccount>, RepositoryError>;

    /// Saves the mutable fields: profile, status and last sync time.
    async fn update(&self, account: &GamingAccount) -> Result<(), RepositoryError>;

    /// Unlinks the account; its unlocks, progress and sync history go with it.
    async fn delete(&self, id: GamingAccountId) -> Result<(), RepositoryError>;

    /// Stores the account's encrypted credential, or deletes it with `None`. `NotFound` if the
    /// account does not exist.
    async fn set_credential(
        &self,
        id: GamingAccountId,
        credential: Option<&EncryptedSecret>,
    ) -> Result<(), RepositoryError>;

    /// The account's encrypted credential, if it has one. `NotFound` if the account does not
    /// exist.
    async fn credential(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<EncryptedSecret>, RepositoryError>;
}

/// Instance-level settings an operator changed for one provider. Anything not set falls back to
/// the provider's defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfigOverrides {
    pub provider: ProviderId,
    /// Disabled providers are not synchronized and cannot be linked.
    pub enabled: bool,
    /// How often scheduled syncs run. At least 15 minutes.
    pub sync_interval: Option<Duration>,
    /// Outbound request budget. It may be stricter than the provider's, never looser than its
    /// published daily cap.
    pub rate_limit: Option<RateLimitPolicy>,
}

/// Instance-level provider settings stored in the database.
#[async_trait]
pub trait ProviderConfigRepository: Send + Sync {
    async fn get(
        &self,
        provider: &ProviderId,
    ) -> Result<Option<ProviderConfigOverrides>, RepositoryError>;

    async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError>;

    async fn upsert(&self, overrides: &ProviderConfigOverrides) -> Result<(), RepositoryError>;
}

/// One game's synchronized data for one account, ready to be stored.
#[derive(Debug, Clone, Copy)]
pub struct GameSnapshot<'a> {
    pub account_id: GamingAccountId,
    pub provider: &'a ProviderId,
    pub game: &'a ProviderGameSummary,
    pub achievements: &'a GameAchievementsSnapshot,
    pub synced_at: DateTime<Utc>,
}

/// What storing a snapshot changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredSnapshot {
    pub provider_game_id: ProviderGameId,
    pub achievements_upserted: u32,
    /// Achievements the provider no longer lists (kept as history, flagged as removed).
    pub achievements_removed: u32,
    pub unlocks_recorded: u32,
    /// Unlocks that disappeared from the provider (for example after a reset).
    pub unlocks_revoked: u32,
}

/// An unlock with its game, for "latest unlocks" lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentUnlockRecord {
    pub account_id: GamingAccountId,
    pub provider_game_id: ProviderGameId,
    pub game_title: String,
    pub achievement_name: Option<String>,
    pub icon_url: Option<String>,
    pub unlocked_at: DateTime<Utc>,
}

/// The game catalog, unlocks and per-game progress.
#[async_trait]
pub trait ProgressRepository: Send + Sync {
    /// Stores a game snapshot in one transaction: upserts the provider game and its
    /// achievements, flags achievements that disappeared, replaces the account's unlocks for the
    /// game and records its progress.
    async fn store_game_snapshot(
        &self,
        snapshot: GameSnapshot<'_>,
    ) -> Result<StoredSnapshot, RepositoryError>;

    /// The account's games with counted progress, most recently played first.
    async fn library(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Vec<(ProviderGame, GameProgressRecord)>, RepositoryError>;

    /// One game's achievements (including removed ones) and the account's unlocks for it.
    async fn game_achievements(
        &self,
        account_id: GamingAccountId,
        provider_game_id: ProviderGameId,
    ) -> Result<(Vec<AchievementRecord>, Vec<UnlockRecord>), RepositoryError>;

    /// The latest unlocks with a known time across these accounts, newest first.
    async fn recent_unlocks(
        &self,
        accounts: &[GamingAccountId],
        limit: u32,
    ) -> Result<Vec<RecentUnlockRecord>, RepositoryError>;
}

/// Synchronization history.
#[async_trait]
pub trait SyncRunRepository: Send + Sync {
    /// Records a started run. `Conflict("uq_sync_runs_one_running")` if the account already has a
    /// running sync: this is what prevents duplicate provider calls.
    async fn start(&self, run: &SyncRun) -> Result<(), RepositoryError>;

    /// Records the outcome of a running run. `NotFound` if it is not running anymore.
    async fn finish(&self, run: &SyncRun) -> Result<(), RepositoryError>;

    /// The account's latest runs, newest first.
    async fn recent(
        &self,
        account_id: GamingAccountId,
        limit: u32,
    ) -> Result<Vec<SyncRun>, RepositoryError>;

    /// Marks the account's running runs as failed (`interrupted`): their worker stopped before
    /// finishing them. Returns how many.
    async fn abandon_running(
        &self,
        account_id: GamingAccountId,
        now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError>;

    /// When the account's latest full run that stored data (succeeded or partial) started.
    async fn latest_full(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Option<DateTime<Utc>>, RepositoryError>;
}

/// Whether a synchronization job waits or runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncJobStatus {
    Queued,
    Running,
}

impl SyncJobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
        }
    }
}

/// A queued or running synchronization. Jobs end by disappearing; outcomes live in `SyncRun`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncJob {
    pub id: SyncJobId,
    pub account_id: GamingAccountId,
    pub trigger: SyncTrigger,
    pub status: SyncJobStatus,
    /// Claims so far, including the current one.
    pub attempts: u32,
    /// Not claimed before this time.
    pub run_after: DateTime<Utc>,
    /// The error that made the job wait for a retry, if any.
    pub last_error: Option<String>,
}

/// The synchronization queue (one job per account).
#[async_trait]
pub trait SyncJobRepository: Send + Sync {
    /// Queues a job for the account, or joins its existing job. A queued job moves earlier when
    /// `run_after` is sooner, and a manual request marks it manual.
    async fn enqueue(
        &self,
        account_id: GamingAccountId,
        trigger: SyncTrigger,
        run_after: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<SyncJob, RepositoryError>;

    /// Queues scheduled jobs for the active accounts of `provider` that have no job and no run
    /// started after `cutoff`. Returns how many were queued.
    async fn enqueue_due(
        &self,
        provider: &ProviderId,
        cutoff: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError>;

    /// Claims the next due job (queued and due, or running with an expired lease) and marks it
    /// running until `lease_until`. Concurrent workers never claim the same job.
    async fn claim(
        &self,
        now: DateTime<Utc>,
        lease_until: DateTime<Utc>,
    ) -> Result<Option<SyncJob>, RepositoryError>;

    /// Keeps a running job's lease alive.
    async fn extend_lease(
        &self,
        id: SyncJobId,
        lease_until: DateTime<Utc>,
    ) -> Result<(), RepositoryError>;

    /// Puts a running job back in the queue until `run_after`.
    async fn reschedule(
        &self,
        id: SyncJobId,
        run_after: DateTime<Utc>,
        error: &str,
        now: DateTime<Utc>,
    ) -> Result<(), RepositoryError>;

    /// Removes a finished job.
    async fn complete(&self, id: SyncJobId) -> Result<(), RepositoryError>;

    /// The jobs of these accounts.
    async fn for_accounts(
        &self,
        accounts: &[GamingAccountId],
    ) -> Result<Vec<SyncJob>, RepositoryError>;
}
