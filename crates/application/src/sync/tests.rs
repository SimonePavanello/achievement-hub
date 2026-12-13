//! Engine, scheduler and service tests with in-memory ports and a scripted provider.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ah_domain::{
    AccountOwnership, AccountStatus, AwardKind, CompletionAward, EmailAddress, ExternalAccountId,
    ExternalAchievementId, ExternalGameId, Field, GamingAccount, ProviderId, SyncMode, SyncStatus,
    SyncTrigger, UnlockVariant, User,
};
use ah_provider_sdk::model::{
    AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkRequest, LinkResponse,
    LinkedAccount, ProviderAchievement, ProviderGameRef, ProviderGameSummary, ProviderHealth,
    ProviderHealthStatus, ProviderProfile, ProviderUnlock, ProviderUnlockEvent,
};
use ah_provider_sdk::{
    AuthMethod, Capability, GamingProvider, IntegrationStatus, ProviderDescriptor, ProviderError,
};
use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use tokio::sync::{Notify, watch};

use super::*;
use crate::persistence::{
    GamingAccountRepository, ProgressRepository, ProviderConfigOverrides, ProviderConfigRepository,
    SyncJobRepository, SyncJobStatus,
};
use crate::secrets::CredentialVault;
use crate::testing::{
    InMemoryAccounts, InMemoryProgress, InMemoryProviderConfig, InMemorySyncJobs, InMemorySyncRuns,
    StaticInstanceSettings, UnconfiguredCipher,
};

// --- A scripted provider ---------------------------------------------------------------------

#[derive(Default)]
struct Script {
    library: Vec<ProviderGameSummary>,
    library_error: Option<ProviderError>,
    /// Per game: an error instead of the snapshot.
    game_errors: HashMap<String, ProviderError>,
    /// Games whose achievements were requested, in order.
    fetched: Vec<String>,
    library_calls: u32,
    /// Games in the unlock feed, and the `since` of every feed request.
    feed: Vec<String>,
    feed_since: Vec<DateTime<Utc>>,
    /// Playtime reported with the achievements, as RetroAchievements does.
    snapshot_playtime: Option<u64>,
}

struct Scripted {
    descriptor: ProviderDescriptor,
    script: Mutex<Script>,
}

fn descriptor() -> ProviderDescriptor {
    ProviderDescriptor::new(
        ProviderId::new("steam").unwrap(),
        "Steam",
        IntegrationStatus::InDevelopment,
        "Test provider.",
    )
    .with_auth_methods([AuthMethod::OpenId2])
    .with_capabilities([
        Capability::Profile,
        Capability::Library,
        Capability::Playtime,
        Capability::AchievementSchema,
        Capability::AchievementProgress,
        Capability::UnlockTimestamps,
    ])
    .with_secret_setting("STEAM_WEB_API_KEY", "Test key.")
}

fn game(id: &str, playtime: u64) -> ProviderGameSummary {
    ProviderGameSummary {
        game: ProviderGameRef {
            external_id: ExternalGameId::new(id).unwrap(),
        },
        title: format!("Game {id}"),
        platform: Field::Available("PC".into()),
        icon_url: Field::Unavailable,
        cover_url: Field::Unavailable,
        playtime_minutes: Field::Available(playtime),
        last_played_at: Field::Unavailable,
        achievements_total: Field::Unavailable,
        achievements_unlocked: Field::Unavailable,
        completion_award: Field::Unsupported,
    }
}

fn snapshot(game: &ProviderGameRef) -> GameAchievementsSnapshot {
    let achievement = |n: u32| ProviderAchievement {
        id: ExternalAchievementId::new(format!("ACH_{n}")).unwrap(),
        name: Field::Available(format!("Achievement {n}")),
        description: Field::Unavailable,
        icon_url: Field::Unavailable,
        locked_icon_url: Field::Unavailable,
        is_secret: Field::Unsupported,
        score: Field::Unsupported,
        trophy_grade: Field::Unsupported,
        category: Field::Unavailable,
        global_unlock_rate: Field::Unsupported,
        display_order: Field::Available(n),
        metadata: serde_json::json!({}),
    };
    GameAchievementsSnapshot {
        game: game.clone(),
        achievements: vec![achievement(0), achievement(1)],
        unlocks: vec![ProviderUnlock {
            achievement: ExternalAchievementId::new("ACH_0").unwrap(),
            variant: UnlockVariant::Standard,
            unlocked_at: Field::Available(Utc::now() - TimeDelta::days(1)),
        }],
        playtime_minutes: Field::Unsupported,
    }
}

#[async_trait]
impl GamingProvider for Scripted {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }
    async fn health_check(&self) -> ProviderHealth {
        ProviderHealth {
            status: ProviderHealthStatus::Operational,
            detail: None,
            checked_at: Utc::now(),
        }
    }
    async fn begin_link(&self, _: LinkRequest) -> Result<LinkChallenge, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn complete_link(&self, _: LinkResponse) -> Result<LinkedAccount, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn fetch_profile(
        &self,
        account: &AccountContext,
    ) -> Result<ProviderProfile, ProviderError> {
        account.budget.acquire().await?;
        Ok(ProviderProfile {
            external_id: account.external_id.clone(),
            display_name: "Fresh name".into(),
            avatar_url: Field::Unavailable,
            profile_url: Field::Unavailable,
            score_totals: Vec::new(),
        })
    }
    async fn fetch_library(
        &self,
        account: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
        account.budget.acquire().await?;
        let mut script = self.script.lock().unwrap();
        script.library_calls += 1;
        match &script.library_error {
            Some(error) => Err(error.clone()),
            None => Ok(script.library.clone()),
        }
    }
    async fn fetch_game_achievements(
        &self,
        account: &AccountContext,
        game: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError> {
        account.budget.acquire().await?;
        let mut script = self.script.lock().unwrap();
        let id = game.external_id.to_string();
        script.fetched.push(id.clone());
        match script.game_errors.get(&id) {
            Some(error) => Err(error.clone()),
            None => {
                let mut snapshot = snapshot(game);
                if let Some(minutes) = script.snapshot_playtime {
                    snapshot.playtime_minutes = Field::Available(minutes);
                }
                Ok(snapshot)
            }
        }
    }
    async fn fetch_unlocks_since(
        &self,
        account: &AccountContext,
        since: DateTime<Utc>,
    ) -> Result<Vec<ProviderUnlockEvent>, ProviderError> {
        if !self.descriptor.supports(Capability::RecentUnlocks) {
            return Err(ProviderError::Unsupported(Capability::RecentUnlocks));
        }
        account.budget.acquire().await?;
        let mut script = self.script.lock().unwrap();
        script.feed_since.push(since);
        Ok(script
            .feed
            .iter()
            .map(|id| ProviderUnlockEvent {
                game: ProviderGameRef {
                    external_id: ExternalGameId::new(id.as_str()).unwrap(),
                },
                unlock: ProviderUnlock {
                    achievement: ExternalAchievementId::new("ACH_1").unwrap(),
                    variant: UnlockVariant::Standard,
                    unlocked_at: Field::Available(Utc::now()),
                },
            })
            .collect())
    }
}

// --- Harness ----------------------------------------------------------------------------------

struct Harness {
    engine: SyncEngine,
    service: SyncService,
    scheduler: SyncScheduler,
    provider: Arc<Scripted>,
    accounts: Arc<InMemoryAccounts>,
    progress: Arc<InMemoryProgress>,
    runs: Arc<InMemorySyncRuns>,
    jobs: Arc<InMemorySyncJobs>,
    config: Arc<InMemoryProviderConfig>,
    user: User,
    account: GamingAccount,
    cancel: watch::Receiver<bool>,
    _cancel_sender: watch::Sender<bool>,
}

async fn harness(library: Vec<ProviderGameSummary>) -> Harness {
    harness_with(descriptor(), library).await
}

async fn harness_with(
    descriptor: ProviderDescriptor,
    library: Vec<ProviderGameSummary>,
) -> Harness {
    let provider = Arc::new(Scripted {
        descriptor,
        script: Mutex::new(Script {
            library,
            ..Script::default()
        }),
    });
    let registry = Arc::new(
        ProviderRegistry::builder()
            .adapter(provider.clone())
            .build()
            .unwrap(),
    );
    let config = Arc::new(InMemoryProviderConfig::default());
    let settings = Arc::new(ProviderSettingsService::new(
        registry.clone(),
        config.clone(),
        Arc::new(StaticInstanceSettings::with("STEAM_WEB_API_KEY", "key")),
    ));
    let accounts = Arc::new(InMemoryAccounts::default());
    let progress = Arc::new(InMemoryProgress::default());
    let runs = Arc::new(InMemorySyncRuns::default());
    let jobs = Arc::new(InMemorySyncJobs::default());
    let engine = SyncEngine::new(
        registry.clone(),
        settings.clone(),
        accounts.clone(),
        progress.clone(),
        runs.clone(),
        jobs.clone(),
        Arc::new(CredentialVault::new(
            Arc::new(UnconfiguredCipher),
            accounts.clone(),
        )),
        SyncSettings {
            breaker_threshold: 2,
            max_attempts: 3,
            ..SyncSettings::default()
        },
    );
    let service = SyncService::new(
        registry.clone(),
        settings.clone(),
        accounts.clone(),
        jobs.clone(),
        runs.clone(),
        Arc::new(Notify::new()),
    );
    let scheduler = SyncScheduler::new(registry, settings, jobs.clone());

    let user = User::new(
        EmailAddress::new("player@example.org").unwrap(),
        "Player",
        Utc::now(),
    )
    .unwrap();
    let account = GamingAccount::link(
        user.id,
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561198000000042").unwrap(),
        AccountOwnership::Verified,
        Utc::now() - TimeDelta::days(30),
    );
    accounts.insert(&account).await.unwrap();
    let (cancel_sender, cancel) = watch::channel(false);
    Harness {
        engine,
        service,
        scheduler,
        provider,
        accounts,
        progress,
        runs,
        jobs,
        config,
        user,
        account,
        cancel,
        _cancel_sender: cancel_sender,
    }
}

impl Harness {
    async fn queue(&self) {
        self.jobs
            .enqueue(self.account.id, SyncTrigger::Manual, Utc::now(), Utc::now())
            .await
            .unwrap();
    }

    async fn run(&self) -> JobOutcome {
        self.engine
            .run_next(&self.cancel)
            .await
            .unwrap()
            .expect("a job was due")
    }

    async fn stored_account(&self) -> GamingAccount {
        self.accounts
            .find_by_id(self.account.id)
            .await
            .unwrap()
            .unwrap()
    }

    fn fetched(&self) -> Vec<String> {
        std::mem::take(&mut self.provider.script.lock().unwrap().fetched)
    }
}

fn finished(outcome: JobOutcome) -> ah_domain::SyncRun {
    match outcome {
        JobOutcome::Finished(run) => run,
        other => panic!("expected a finished run, got {other:?}"),
    }
}

// --- Engine -------------------------------------------------------------------------------------

#[tokio::test]
async fn the_first_run_is_full_and_stores_every_game() {
    let h = harness(vec![game("10", 120), game("20", 0)]).await;
    h.queue().await;

    let run = finished(h.run().await);
    assert_eq!(run.mode, SyncMode::Full);
    assert_eq!(run.status, SyncStatus::Succeeded);
    assert_eq!(run.trigger, SyncTrigger::Manual);
    assert_eq!(run.stats.games_synced, 2);
    assert_eq!(run.stats.achievements_upserted, 4);
    assert_eq!(run.stats.unlocks_recorded, 2);
    assert_eq!(run.stats.api_calls, 4, "profile, library and two games");
    assert_eq!(h.fetched(), vec!["10", "20"]);
    assert_eq!(h.progress.library(h.account.id).await.unwrap().len(), 2);

    let account = h.stored_account().await;
    assert!(account.last_synced_at.is_some());
    assert_eq!(account.display_name.as_deref(), Some("Fresh name"));
    assert!(h.jobs.all().is_empty(), "the job is done");
    assert!(h.engine.run_next(&h.cancel).await.unwrap().is_none());
}

#[tokio::test]
async fn later_runs_only_fetch_what_changed() {
    let h = harness(vec![game("10", 120), game("20", 0)]).await;
    h.queue().await;
    finished(h.run().await);
    h.fetched();

    {
        let mut script = h.provider.script.lock().unwrap();
        script.library = vec![game("10", 150), game("20", 0), game("30", 5)];
    }
    h.queue().await;
    let run = finished(h.run().await);
    assert_eq!(run.mode, SyncMode::Incremental);
    assert_eq!(h.fetched(), vec!["10", "30"], "played again, and new");
    assert_eq!(run.stats.api_calls, 3, "no profile on incremental runs");
}

/// A provider like RetroAchievements: counts and awards in the library, playtime per game, an
/// unlock feed.
fn retro_like() -> ProviderDescriptor {
    descriptor().with_capabilities([
        Capability::Profile,
        Capability::Library,
        Capability::Playtime,
        Capability::AchievementSchema,
        Capability::AchievementProgress,
        Capability::UnlockTimestamps,
        Capability::HardcoreMode,
        Capability::CompletionAwards,
        Capability::RecentUnlocks,
    ])
}

fn retro_game(id: &str, unlocked: u32, award: Option<AwardKind>) -> ProviderGameSummary {
    ProviderGameSummary {
        playtime_minutes: Field::Unsupported,
        achievements_total: Field::Available(2),
        achievements_unlocked: Field::Available(unlocked),
        completion_award: award.map_or(Field::Unavailable, |kind| {
            Field::Available(CompletionAward {
                kind,
                awarded_at: None,
            })
        }),
        ..game(id, 0)
    }
}

#[tokio::test]
async fn incremental_runs_follow_counts_awards_and_the_unlock_feed() {
    let h = harness_with(
        retro_like(),
        vec![
            retro_game("1", 1, None),
            retro_game("2", 1, None),
            retro_game("3", 1, None),
            retro_game("4", 1, None),
        ],
    )
    .await;
    h.provider.script.lock().unwrap().snapshot_playtime = Some(95);
    h.queue().await;
    finished(h.run().await);
    h.fetched();
    let stored = h.progress.library(h.account.id).await.unwrap();
    assert_eq!(
        stored[0].1.playtime_minutes,
        Some(95),
        "playtime reported with the achievements is kept"
    );
    assert!(
        h.provider.script.lock().unwrap().feed_since.is_empty(),
        "a full run reads everything"
    );

    {
        let mut script = h.provider.script.lock().unwrap();
        script.library = vec![
            retro_game("1", 2, None),
            retro_game("2", 1, Some(AwardKind::BeatenSoftcore)),
            retro_game("3", 1, None),
            retro_game("4", 1, None),
        ];
        script.feed = vec!["3".into(), "99".into()];
    }
    let last_synced = h.stored_account().await.last_synced_at.unwrap();
    h.queue().await;
    let run = finished(h.run().await);
    assert_eq!(run.mode, SyncMode::Incremental);
    assert_eq!(
        h.fetched(),
        vec!["1", "2", "3"],
        "a new unlock, a new award, and an unlock in the feed; unknown games are ignored"
    );
    assert_eq!(
        h.provider.script.lock().unwrap().feed_since,
        vec![last_synced - TimeDelta::hours(1)],
        "unlocks since the last synchronization, with a margin"
    );
    let stored = h.progress.library(h.account.id).await.unwrap();
    let award = stored
        .iter()
        .find(|(game, _)| game.external_id.as_str() == "2")
        .and_then(|(_, progress)| progress.completion_award);
    assert_eq!(
        award.map(|award| award.kind),
        Some(AwardKind::BeatenSoftcore)
    );
}

#[tokio::test]
async fn a_game_that_fails_does_not_stop_the_others() {
    let h = harness(vec![game("10", 1), game("20", 1), game("30", 1)]).await;
    h.provider.script.lock().unwrap().game_errors.insert(
        "20".into(),
        ProviderError::InvalidResponse {
            reason: "schema drift".into(),
        },
    );
    h.queue().await;
    let run = finished(h.run().await);
    assert_eq!(run.status, SyncStatus::Partial);
    assert_eq!(run.stats.games_synced, 2);
    let failure = run.failure.unwrap();
    assert_eq!(failure.kind, "game_errors");
    assert!(failure.message.contains("Game 20"));
    assert!(h.stored_account().await.last_synced_at.is_some());
}

#[tokio::test]
async fn transient_failures_retry_with_backoff_then_give_up() {
    let h = harness(vec![game("10", 1)]).await;
    h.provider.script.lock().unwrap().library_error = Some(ProviderError::Unavailable {
        reason: "timeout".into(),
    });
    h.queue().await;

    let JobOutcome::Rescheduled { run_after, run } = h.run().await else {
        panic!("a transient failure waits for a retry");
    };
    let run = run.unwrap();
    assert_eq!(run.status, SyncStatus::Failed);
    assert_eq!(run.failure.unwrap().kind, "unavailable");
    assert!(run_after > Utc::now());
    let job = &h.jobs.all()[0];
    assert_eq!(job.status, SyncJobStatus::Queued);
    assert!(job.last_error.as_deref().unwrap().contains("timeout"));
    assert_eq!(h.stored_account().await.last_synced_at, None);

    // Make the retry due; after `max_attempts` claims the job ends.
    for attempt in 2..=3 {
        h.jobs.jobs.lock().unwrap()[0].0.run_after = Utc::now() - TimeDelta::seconds(1);
        // The breaker (threshold 2) would hold the second attempt back; reset it like a success.
        h.engine.breaker_reset_for_tests();
        let outcome = h.run().await;
        if attempt < 3 {
            assert!(
                matches!(outcome, JobOutcome::Rescheduled { .. }),
                "{outcome:?}"
            );
        } else {
            assert!(matches!(outcome, JobOutcome::Finished(_)), "{outcome:?}");
        }
    }
    assert!(h.jobs.all().is_empty());
}

#[tokio::test]
async fn private_profiles_ask_the_user_to_act() {
    let h = harness(vec![game("10", 1)]).await;
    h.provider.script.lock().unwrap().library_error = Some(ProviderError::PrivateProfile);
    h.queue().await;
    let run = finished(h.run().await);
    assert_eq!(run.status, SyncStatus::Failed);
    assert_eq!(run.failure.unwrap().kind, "private_profile");
    assert_eq!(
        h.stored_account().await.status,
        AccountStatus::NeedsAttention
    );
    assert!(h.jobs.all().is_empty(), "retrying would not help");

    h.queue().await;
    assert_eq!(
        h.run().await,
        JobOutcome::Dropped("the account is not active".into())
    );
}

#[tokio::test]
async fn a_failing_provider_is_left_alone_for_a_while() {
    let h = harness(vec![game("10", 1)]).await;
    h.provider.script.lock().unwrap().library_error = Some(ProviderError::Unavailable {
        reason: "down".into(),
    });
    for _ in 0..2 {
        h.queue().await;
        let _ = h.run().await;
        h.jobs.jobs.lock().unwrap()[0].0.run_after = Utc::now() - TimeDelta::seconds(1);
    }
    let calls = h.provider.script.lock().unwrap().library_calls;

    let JobOutcome::Rescheduled { run, .. } = h.run().await else {
        panic!("the open circuit postpones the job");
    };
    assert!(run.is_none(), "no run is started while the circuit is open");
    assert_eq!(
        h.provider.script.lock().unwrap().library_calls,
        calls,
        "Steam was not called"
    );
}

#[tokio::test]
async fn interrupted_runs_are_closed_and_resumed() {
    let h = harness(vec![game("10", 1), game("20", 1)]).await;
    let (stop, cancel) = watch::channel(false);
    stop.send(true).unwrap();
    h.queue().await;
    let outcome = h.engine.run_next(&cancel).await.unwrap().unwrap();
    let JobOutcome::Rescheduled { run, .. } = outcome else {
        panic!("a shutdown puts the job back: {outcome:?}");
    };
    assert_eq!(run.unwrap().failure.unwrap().kind, "unavailable");

    // A worker that died mid-run left a running run behind: the next claim closes it.
    let stale = ah_domain::SyncRun::start(
        h.account.id,
        SyncTrigger::Scheduled,
        SyncMode::Full,
        Utc::now(),
    );
    h.runs.0.lock().unwrap().push(stale.clone());
    h.jobs.jobs.lock().unwrap()[0].0.run_after = Utc::now() - TimeDelta::seconds(1);
    let run = finished(h.run().await);
    assert_eq!(run.status, SyncStatus::Succeeded);
    let closed = h
        .runs
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.id == stale.id)
        .cloned()
        .unwrap();
    assert_eq!(closed.failure.unwrap().kind, "interrupted");
}

#[tokio::test]
async fn jobs_of_unusable_providers_are_dropped() {
    let h = harness(vec![game("10", 1)]).await;
    h.config
        .upsert(&ProviderConfigOverrides {
            provider: ProviderId::new("steam").unwrap(),
            enabled: false,
            sync_interval: None,
            rate_limit: None,
        })
        .await
        .unwrap();
    h.queue().await;
    assert!(matches!(h.run().await, JobOutcome::Dropped(_)));
    assert_eq!(h.provider.script.lock().unwrap().library_calls, 0);
}

// --- Service and scheduler -------------------------------------------------------------------

#[tokio::test]
async fn users_queue_manual_syncs_of_their_own_accounts() {
    let h = harness(vec![game("10", 1)]).await;
    let now = Utc::now();
    let job = h.service.request(&h.user, h.account.id, now).await.unwrap();
    assert_eq!(job.trigger, SyncTrigger::Manual);
    let again = h.service.request(&h.user, h.account.id, now).await.unwrap();
    assert_eq!(again.id, job.id, "another click joins the queued job");

    let stranger = User::new(
        EmailAddress::new("other@example.org").unwrap(),
        "Other",
        now,
    )
    .unwrap();
    assert_eq!(
        h.service
            .request(&stranger, h.account.id, now)
            .await
            .unwrap_err(),
        SyncError::NotFound
    );

    let overview = h.service.overview(&h.user).await.unwrap();
    assert_eq!(overview[0].job.as_ref().map(|job| job.id), Some(job.id));
    assert_eq!(overview[0].last_run, None);

    finished(h.run().await);
    let overview = h.service.overview(&h.user).await.unwrap();
    assert_eq!(overview[0].job, None);
    assert_eq!(
        overview[0].last_run.as_ref().map(|run| run.status),
        Some(SyncStatus::Succeeded)
    );
    assert_eq!(
        h.service
            .history(&h.user, h.account.id, 10)
            .await
            .unwrap()
            .len(),
        1
    );

    let mut paused = h.stored_account().await;
    paused.status = AccountStatus::NeedsAttention;
    h.accounts.update(&paused).await.unwrap();
    assert!(matches!(
        h.service.request(&h.user, h.account.id, now).await,
        Err(SyncError::NotSyncable(_))
    ));
}

#[tokio::test]
async fn the_scheduler_queues_accounts_past_their_provider_interval() {
    let h = harness(Vec::new()).await;
    let now: DateTime<Utc> = Utc::now();
    h.scheduler.enqueue_due(now).await.unwrap();
    let calls = h.jobs.due_calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![(ProviderId::new("steam").unwrap(), now - TimeDelta::hours(6))]
    );

    h.config
        .upsert(&ProviderConfigOverrides {
            provider: ProviderId::new("steam").unwrap(),
            enabled: false,
            sync_interval: None,
            rate_limit: None,
        })
        .await
        .unwrap();
    h.scheduler.enqueue_due(now).await.unwrap();
    assert_eq!(
        h.jobs.due_calls.lock().unwrap().len(),
        1,
        "disabled providers are skipped"
    );
}
