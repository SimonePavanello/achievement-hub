//! What the API needs: queue a manual sync, read status and history.

use std::sync::Arc;
use std::time::Duration;

use ah_domain::{AccountStatus, GamingAccount, GamingAccountId, SyncRun, SyncTrigger, User};
use chrono::{DateTime, Utc};
use tokio::sync::Notify;

use crate::persistence::{
    GamingAccountRepository, RepositoryError, SyncJob, SyncJobRepository, SyncRunRepository,
};
use crate::provider_config::ProviderSettingsService;
use crate::providers::ProviderRegistry;
use crate::rate_limit::{RateDecision, RateLimiter};

/// Why a sync could not be queued or read. Messages are safe to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// The account does not exist or belongs to someone else.
    #[error("gaming account not found")]
    NotFound,
    #[error("{0}")]
    NotSyncable(String),
    #[error("too many sync requests, try again later")]
    Throttled { retry_after: Duration },
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// An account's queued or running job and its latest run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSync {
    pub account_id: GamingAccountId,
    pub job: Option<SyncJob>,
    pub last_run: Option<SyncRun>,
}

/// Sync requests and status for signed-in users.
pub struct SyncService {
    registry: Arc<ProviderRegistry>,
    settings: Arc<ProviderSettingsService>,
    accounts: Arc<dyn GamingAccountRepository>,
    jobs: Arc<dyn SyncJobRepository>,
    runs: Arc<dyn SyncRunRepository>,
    wake: Arc<Notify>,
    requests_per_user: RateLimiter,
}

impl SyncService {
    pub fn new(
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
        accounts: Arc<dyn GamingAccountRepository>,
        jobs: Arc<dyn SyncJobRepository>,
        runs: Arc<dyn SyncRunRepository>,
        wake: Arc<Notify>,
    ) -> Self {
        Self {
            registry,
            settings,
            accounts,
            jobs,
            runs,
            wake,
            // Repeated clicks join the same job anyway; this bounds the queries.
            requests_per_user: RateLimiter::new(30, Duration::from_secs(60 * 60)),
        }
    }

    async fn owned(&self, user: &User, id: GamingAccountId) -> Result<GamingAccount, SyncError> {
        self.accounts
            .find_by_id(id)
            .await?
            .filter(|account| account.user_id == user.id)
            .ok_or(SyncError::NotFound)
    }

    /// Queues a manual sync of one of the user's accounts, or joins its queued or running job.
    pub async fn request(
        &self,
        user: &User,
        account_id: GamingAccountId,
        now: DateTime<Utc>,
    ) -> Result<SyncJob, SyncError> {
        if let RateDecision::Limited { retry_after } =
            self.requests_per_user.check(&user.id.to_string(), now)
        {
            return Err(SyncError::Throttled { retry_after });
        }
        let account = self.owned(user, account_id).await?;
        match account.status {
            AccountStatus::Active => {}
            AccountStatus::NeedsAttention => {
                return Err(SyncError::NotSyncable(
                    "the account needs attention: link it again or check its privacy settings"
                        .into(),
                ));
            }
            AccountStatus::Disabled => {
                return Err(SyncError::NotSyncable("synchronization is paused".into()));
            }
        }
        let provider = &account.provider;
        let name = self.registry.descriptor(provider).map_or_else(
            || provider.to_string(),
            |descriptor| descriptor.display_name.clone(),
        );
        if self.registry.adapter(provider).is_none() {
            return Err(SyncError::NotSyncable(format!(
                "{name} cannot be synchronized yet"
            )));
        }
        let usable = self
            .settings
            .setup(provider)
            .await
            .map(|setup| setup.is_usable())
            .unwrap_or(false);
        if !usable {
            return Err(SyncError::NotSyncable(format!(
                "{name} is disabled or not configured on this instance"
            )));
        }

        let job = self
            .jobs
            .enqueue(account.id, SyncTrigger::Manual, now, now)
            .await?;
        self.wake.notify_one();
        Ok(job)
    }

    /// The sync state of the user's accounts.
    pub async fn overview(&self, user: &User) -> Result<Vec<AccountSync>, SyncError> {
        let accounts = self.accounts.list_for_user(user.id).await?;
        let ids: Vec<_> = accounts.iter().map(|account| account.id).collect();
        let jobs = self.jobs.for_accounts(&ids).await?;
        let mut overview = Vec::with_capacity(accounts.len());
        for account in accounts {
            let last_run = self.runs.recent(account.id, 1).await?.into_iter().next();
            overview.push(AccountSync {
                account_id: account.id,
                job: jobs
                    .iter()
                    .find(|job| job.account_id == account.id)
                    .cloned(),
                last_run,
            });
        }
        Ok(overview)
    }

    /// The latest runs of one of the user's accounts, newest first.
    pub async fn history(
        &self,
        user: &User,
        account_id: GamingAccountId,
        limit: u32,
    ) -> Result<Vec<SyncRun>, SyncError> {
        let account = self.owned(user, account_id).await?;
        Ok(self.runs.recent(account.id, limit).await?)
    }
}
