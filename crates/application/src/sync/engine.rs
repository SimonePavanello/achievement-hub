//! The synchronization engine: runs one job from the queue.
//!
//! 1. Claims a due job (with a lease) and checks the account and its provider.
//! 2. Starts a [`SyncRun`]: full the first time and then weekly, incremental otherwise.
//! 3. Fetches the library, then the achievements of every game that needs it, storing each game
//!    in its own transaction through [`SnapshotService`]. A full run takes every game. An
//!    incremental run takes the games that are new, or whose library entry differs from what is
//!    stored (playtime, last play time, achievement counts, award), and, for providers with an
//!    unlock feed, the games with unlocks since the last synchronization.
//! 4. Finishes the run (succeeded, partial or failed) and the job: done, or back in the queue
//!    with exponential backoff when the provider is temporarily unavailable.
//!
//! Every request goes through the provider's [`ProviderLimiter`]; a provider that keeps failing
//! trips its [`CircuitBreaker`], and its jobs wait without calling it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ah_domain::{
    AccountStatus, Field, GameProgressRecord, GamingAccount, ProviderId, SyncFailure, SyncMode,
    SyncRun, SyncStats, SyncStatus,
};
use ah_provider_sdk::model::{AccountContext, ProviderGameSummary};
use ah_provider_sdk::{Capability, GamingProvider, ProviderError, RateLimitPolicy};
use chrono::{DateTime, TimeDelta, Utc};
use tokio::sync::watch;

use crate::persistence::{
    GamingAccountRepository, ProgressRepository, RepositoryError, SyncJob, SyncJobRepository,
    SyncRunRepository,
};
use crate::progress::{SnapshotError, SnapshotService};
use crate::provider_config::ProviderSettingsService;
use crate::providers::ProviderRegistry;
use crate::secrets::CredentialVault;
use crate::sync::limits::{CircuitBreaker, ProviderLimiter, RunBudget, backoff, random_fraction};

/// How far before the last synchronization an incremental run asks for unlocks.
const FEED_MARGIN: TimeDelta = TimeDelta::hours(1);

/// Whether a library entry says that the stored progress is out of date. Values the library
/// does not report are not compared: some providers report playtime only per game, or the last
/// play time of recent games only.
fn out_of_date(game: &ProviderGameSummary, progress: &GameProgressRecord) -> bool {
    progress.synced_at.is_none()
        || game
            .playtime_minutes
            .value()
            .is_some_and(|minutes| progress.playtime_minutes != Some(*minutes))
        || game
            .last_played_at
            .value()
            .is_some_and(|at| progress.last_played_at != Some(*at))
        || game
            .achievements_total
            .value()
            .is_some_and(|total| *total != progress.achievements_total)
        || game
            .achievements_unlocked
            .value()
            .is_some_and(|unlocked| *unlocked != progress.unlocked)
        || (!matches!(game.completion_award, Field::Unsupported)
            && game.completion_award.value().copied() != progress.completion_award)
}

/// Tuning of the engine. [`SyncSettings::default`] suits a self-hosted instance.
#[derive(Debug, Clone)]
pub struct SyncSettings {
    /// Language requested for names and descriptions (BCP 47), when the provider supports it.
    pub locale: Option<String>,
    /// How long a claimed job stays reserved without a sign of life from its worker.
    pub lease: TimeDelta,
    /// Claims of a job before a transient failure ends it.
    pub max_attempts: u32,
    /// A full run happens at least this often; runs in between are incremental.
    pub full_sync_every: TimeDelta,
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    /// Consecutive transient failures that suspend calls to a provider, and for how long.
    pub breaker_threshold: u32,
    pub breaker_cooldown: TimeDelta,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            locale: None,
            lease: TimeDelta::minutes(15),
            max_attempts: 5,
            full_sync_every: TimeDelta::days(7),
            backoff_base: Duration::from_secs(30),
            backoff_cap: Duration::from_secs(60 * 60),
            breaker_threshold: 5,
            breaker_cooldown: TimeDelta::minutes(5),
        }
    }
}

/// What happened to a claimed job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    /// The job ran to an end (any status); the run is in the history.
    Finished(SyncRun),
    /// The job waits in the queue until `run_after`.
    Rescheduled {
        run_after: DateTime<Utc>,
        run: Option<SyncRun>,
    },
    /// The job was dropped without a run (account gone, paused, or provider not usable).
    Dropped(String),
}

/// How a run ended before the bookkeeping.
struct Report {
    stats: SyncStats,
    failed_games: Vec<String>,
    /// The error that stopped the run early, if any.
    fatal: Option<ProviderError>,
}

/// Classified name of a provider error, stored as the run's `error_kind`.
pub fn error_kind(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Unsupported(_) => "unsupported",
        ProviderError::NotConfigured(_) => "not_configured",
        ProviderError::Unauthorized => "unauthorized",
        ProviderError::PrivateProfile => "private_profile",
        ProviderError::NotFound => "not_found",
        ProviderError::RateLimited { .. } => "rate_limited",
        ProviderError::Unavailable { .. } => "unavailable",
        ProviderError::InvalidResponse { .. } => "invalid_response",
    }
}

/// Runs synchronization jobs.
pub struct SyncEngine {
    registry: Arc<ProviderRegistry>,
    settings: Arc<ProviderSettingsService>,
    accounts: Arc<dyn GamingAccountRepository>,
    progress: Arc<dyn ProgressRepository>,
    snapshots: SnapshotService,
    runs: Arc<dyn SyncRunRepository>,
    jobs: Arc<dyn SyncJobRepository>,
    vault: Arc<CredentialVault>,
    config: SyncSettings,
    limiters: Mutex<HashMap<ProviderId, Arc<ProviderLimiter>>>,
    breaker: CircuitBreaker,
}

impl SyncEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
        accounts: Arc<dyn GamingAccountRepository>,
        progress: Arc<dyn ProgressRepository>,
        runs: Arc<dyn SyncRunRepository>,
        jobs: Arc<dyn SyncJobRepository>,
        vault: Arc<CredentialVault>,
        config: SyncSettings,
    ) -> Self {
        let breaker = CircuitBreaker::new(config.breaker_threshold, config.breaker_cooldown);
        Self {
            snapshots: SnapshotService::new(registry.clone(), progress.clone()),
            registry,
            settings,
            accounts,
            progress,
            runs,
            jobs,
            vault,
            config,
            limiters: Mutex::new(HashMap::new()),
            breaker,
        }
    }

    /// Closes every circuit (tests).
    #[cfg(test)]
    pub(crate) fn breaker_reset_for_tests(&self) {
        self.breaker.reset();
    }

    /// The shared limiter of a provider, rebuilt when its policy changes.
    fn limiter(
        &self,
        provider: &ProviderId,
        policy: Option<RateLimitPolicy>,
    ) -> Option<Arc<ProviderLimiter>> {
        let mut limiters = self.limiters.lock().expect("limiter lock");
        let Some(policy) = policy else {
            limiters.remove(provider);
            return None;
        };
        let limiter = limiters
            .entry(provider.clone())
            .and_modify(|limiter| {
                if limiter.policy() != policy {
                    *limiter = Arc::new(ProviderLimiter::new(policy));
                }
            })
            .or_insert_with(|| Arc::new(ProviderLimiter::new(policy)));
        Some(limiter.clone())
    }

    /// Claims and runs the next due job. `Ok(None)` when the queue has nothing due. `cancel`
    /// stops a run between two games (the job goes back to the queue).
    pub async fn run_next(
        &self,
        cancel: &watch::Receiver<bool>,
    ) -> Result<Option<JobOutcome>, RepositoryError> {
        let now = Utc::now();
        let Some(job) = self.jobs.claim(now, now + self.config.lease).await? else {
            return Ok(None);
        };
        self.process(job, cancel).await.map(Some)
    }

    async fn drop_job(&self, job: &SyncJob, reason: &str) -> Result<JobOutcome, RepositoryError> {
        tracing::info!(account = %job.account_id, reason, "sync job dropped");
        self.jobs.complete(job.id).await?;
        Ok(JobOutcome::Dropped(reason.to_owned()))
    }

    async fn reschedule(
        &self,
        job: &SyncJob,
        run_after: DateTime<Utc>,
        error: &str,
        run: Option<SyncRun>,
    ) -> Result<JobOutcome, RepositoryError> {
        self.jobs
            .reschedule(job.id, run_after, error, Utc::now())
            .await?;
        Ok(JobOutcome::Rescheduled { run_after, run })
    }

    async fn process(
        &self,
        job: SyncJob,
        cancel: &watch::Receiver<bool>,
    ) -> Result<JobOutcome, RepositoryError> {
        let now = Utc::now();
        let Some(mut account) = self.accounts.find_by_id(job.account_id).await? else {
            return self.drop_job(&job, "the account no longer exists").await;
        };
        if account.status != AccountStatus::Active {
            return self.drop_job(&job, "the account is not active").await;
        }
        let provider = account.provider.clone();
        let Some(adapter) = self.registry.adapter(&provider) else {
            return self.drop_job(&job, "the provider has no integration").await;
        };
        let setup = match self.settings.setup(&provider).await {
            Ok(setup) => setup,
            Err(error) => {
                tracing::warn!(error = %error, "could not read the provider setup");
                return self
                    .reschedule(
                        &job,
                        now + TimeDelta::minutes(5),
                        "provider setup unavailable",
                        None,
                    )
                    .await;
            }
        };
        if !setup.is_usable() {
            return self
                .drop_job(&job, "the provider is disabled or not configured")
                .await;
        }
        if let Some(until) = self.breaker.open_until(&provider, now) {
            return self
                .reschedule(&job, until, "the provider is temporarily unavailable", None)
                .await;
        }

        // A run left `running` by a worker that stopped is closed before a new one starts.
        let abandoned = self.runs.abandon_running(account.id, now).await?;
        if abandoned > 0 {
            tracing::warn!(account = %account.id, "closed an interrupted sync run");
        }
        let mode = match self.runs.latest_full(account.id).await? {
            Some(started) if started > now - self.config.full_sync_every => SyncMode::Incremental,
            _ => SyncMode::Full,
        };
        let run = SyncRun::start(account.id, job.trigger, mode, now);
        match self.runs.start(&run).await {
            Ok(()) => {}
            Err(RepositoryError::Conflict(_)) => {
                return self
                    .reschedule(
                        &job,
                        now + TimeDelta::minutes(1),
                        "another run is in progress",
                        None,
                    )
                    .await;
            }
            Err(error) => return Err(error),
        }

        let budget = Arc::new(RunBudget::new(self.limiter(&provider, setup.rate_limit)));
        let report = match self.vault.load(account.id).await {
            Ok(credential) => {
                let context = AccountContext::new(provider.clone(), account.external_id.clone())
                    .with_credential(credential)
                    .with_locale(self.config.locale.clone())
                    .with_budget(budget.clone());
                self.sync(adapter.as_ref(), &mut account, &context, mode, &job, cancel)
                    .await?
            }
            Err(error) => {
                tracing::error!(error = %error, "could not load a gaming account credential");
                Report {
                    stats: SyncStats::default(),
                    failed_games: Vec::new(),
                    fatal: Some(ProviderError::NotConfigured(
                        "the account's credential could not be read".into(),
                    )),
                }
            }
        };
        let mut stats = report.stats;
        stats.api_calls = budget.calls();

        self.finish(job, account, run, report.fatal, report.failed_games, stats)
            .await
    }

    /// Fetches and stores the account's data. Storage errors abort the run; provider errors are
    /// reported.
    async fn sync(
        &self,
        adapter: &dyn GamingProvider,
        account: &mut GamingAccount,
        context: &AccountContext,
        mode: SyncMode,
        job: &SyncJob,
        cancel: &watch::Receiver<bool>,
    ) -> Result<Report, RepositoryError> {
        let mut report = Report {
            stats: SyncStats::default(),
            failed_games: Vec::new(),
            fatal: None,
        };
        let provider = &account.provider.clone();

        if mode == SyncMode::Full {
            match adapter.fetch_profile(context).await {
                Ok(profile) => {
                    account.display_name = Some(profile.display_name);
                    if let Some(url) = profile.avatar_url.value() {
                        account.avatar_url = Some(url.to_string());
                    }
                    if let Some(url) = profile.profile_url.value() {
                        account.profile_url = Some(url.to_string());
                    }
                }
                Err(error) => return Ok(self.stop(report, error, provider)),
            }
        }

        let library = match adapter.fetch_library(context).await {
            Ok(library) => library,
            Err(error) => return Ok(self.stop(report, error, provider)),
        };
        self.breaker.record_success(provider);

        // Games with unlocks since the last synchronization, from the provider's feed. The
        // margin covers clocks that disagree and unlocks reported late.
        let mut unlocked_since = HashSet::new();
        if mode == SyncMode::Incremental && adapter.descriptor().supports(Capability::RecentUnlocks)
        {
            if let Some(last) = account.last_synced_at {
                match adapter
                    .fetch_unlocks_since(context, last - FEED_MARGIN)
                    .await
                {
                    Ok(events) => unlocked_since.extend(
                        events
                            .into_iter()
                            .map(|event| event.game.external_id.to_string()),
                    ),
                    Err(error) => return Ok(self.stop(report, error, provider)),
                }
            }
        }

        let stored: HashMap<String, _> = self
            .progress
            .library(account.id)
            .await?
            .into_iter()
            .map(|(game, progress)| (game.external_id.to_string(), progress))
            .collect();
        let games: Vec<&ProviderGameSummary> = library
            .iter()
            .filter(|game| {
                let id = game.game.external_id.as_str();
                mode == SyncMode::Full
                    || unlocked_since.contains(id)
                    || stored
                        .get(id)
                        .is_none_or(|progress| out_of_date(game, progress))
            })
            .collect();
        tracing::info!(
            account = %account.id,
            mode = mode.as_str(),
            library = library.len(),
            to_sync = games.len(),
            "synchronizing"
        );

        for game in games {
            if *cancel.borrow() {
                report.fatal = Some(ProviderError::Unavailable {
                    reason: "the synchronization was interrupted by a shutdown".into(),
                });
                break;
            }
            let _ = self
                .jobs
                .extend_lease(job.id, Utc::now() + self.config.lease)
                .await;
            match adapter.fetch_game_achievements(context, &game.game).await {
                Ok(snapshot) => {
                    match self
                        .snapshots
                        .store(account, game, &snapshot, Utc::now())
                        .await
                    {
                        Ok(stored) => {
                            report.stats.games_synced += 1;
                            report.stats.achievements_upserted += stored.achievements_upserted;
                            report.stats.unlocks_recorded += stored.unlocks_recorded;
                        }
                        Err(SnapshotError::Repository(error)) => return Err(error),
                        Err(error) => {
                            tracing::warn!(game = %game.title, error = %error, "game not stored");
                            report.failed_games.push(game.title.clone());
                        }
                    }
                }
                Err(error)
                    if error.is_transient()
                        || error.requires_user_action()
                        || matches!(error, ProviderError::NotConfigured(_)) =>
                {
                    return Ok(self.stop(report, error, provider));
                }
                Err(error) => {
                    tracing::warn!(game = %game.title, error = %error, "game not synchronized");
                    report.failed_games.push(game.title.clone());
                }
            }
        }
        Ok(report)
    }

    /// Ends the run early on `error`; transient errors count towards the circuit breaker.
    fn stop(&self, mut report: Report, error: ProviderError, provider: &ProviderId) -> Report {
        if error.is_transient() {
            self.breaker.record_failure(provider, Utc::now());
        }
        report.fatal = Some(error);
        report
    }

    async fn finish(
        &self,
        job: SyncJob,
        mut account: GamingAccount,
        mut run: SyncRun,
        fatal: Option<ProviderError>,
        failed_games: Vec<String>,
        stats: SyncStats,
    ) -> Result<JobOutcome, RepositoryError> {
        let now = Utc::now();
        let games_failure = (!failed_games.is_empty()).then(|| SyncFailure {
            kind: "game_errors".into(),
            message: format!(
                "{} game(s) could not be synchronized: {}",
                failed_games.len(),
                failed_games
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
        let (status, failure) = match &fatal {
            None if games_failure.is_none() => (SyncStatus::Succeeded, None),
            None => (SyncStatus::Partial, games_failure),
            Some(error) => {
                let failure = SyncFailure {
                    kind: error_kind(error).into(),
                    message: error.to_string(),
                };
                let status = if stats.games_synced > 0 {
                    SyncStatus::Partial
                } else {
                    SyncStatus::Failed
                };
                (status, Some(failure))
            }
        };
        run.finish(status, stats, failure, now)
            .expect("a running run finishes with a final status");
        self.runs.finish(&run).await?;

        if status != SyncStatus::Failed {
            account.last_synced_at = Some(now);
        }
        if fatal
            .as_ref()
            .is_some_and(ProviderError::requires_user_action)
        {
            account.status = AccountStatus::NeedsAttention;
        }
        self.accounts.update(&account).await?;
        tracing::info!(
            account = %account.id,
            status = status.as_str(),
            games = stats.games_synced,
            calls = stats.api_calls,
            "sync run finished"
        );

        match fatal {
            Some(error) if error.is_transient() && job.attempts < self.config.max_attempts => {
                let delay = backoff(
                    job.attempts,
                    self.config.backoff_base,
                    self.config.backoff_cap,
                    error.retry_after(),
                    random_fraction(),
                );
                let run_after = now + TimeDelta::from_std(delay).unwrap_or(TimeDelta::hours(1));
                self.reschedule(&job, run_after, &error.to_string(), Some(run))
                    .await
            }
            _ => {
                self.jobs.complete(job.id).await?;
                Ok(JobOutcome::Finished(run))
            }
        }
    }
}
