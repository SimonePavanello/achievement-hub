//! Integration tests of the PostgreSQL repositories.
//!
//! Ignored by default, like `tests/postgres.rs`. `scripts/check.*` and CI run them against a
//! dedicated test database. Every test creates its own users and games, so tests can run in
//! parallel against the same database.

use std::sync::Arc;
use std::time::Duration;

use ah_application::domain::{
    AccountOwnership, AccountStatus, AwardKind, CompletionAward, EmailAddress, ExternalAccountId,
    ExternalAchievementId, ExternalGameId, Field, GamingAccount, Percentage, ProviderId, Score,
    ScoreKind, SyncFailure, SyncMode, SyncRun, SyncStats, SyncStatus, SyncTrigger, UnlockVariant,
    User,
};
use ah_application::persistence::{
    AuditLog, GameSnapshot, GamingAccountRepository, ProgressRepository, ProviderConfigOverrides,
    ProviderConfigRepository, RepositoryError, SessionRepository, SyncRunRepository,
    UserRepository,
};
use ah_application::provider_sdk::RateLimitPolicy;
use ah_application::provider_sdk::model::{
    GameAchievementsSnapshot, ProviderAchievement, ProviderGameRef, ProviderGameSummary,
    ProviderUnlock,
};
use ah_application::secrets::CredentialVault;
use ah_infrastructure::config::Settings;
use ah_infrastructure::crypto::AesGcmCipher;
use ah_infrastructure::database;
use ah_infrastructure::repositories::{
    PgAuditLog, PgGamingAccountRepository, PgLinkAttemptRepository, PgProgressRepository,
    PgProviderConfigRepository, PgSessionRepository, PgSyncJobRepository, PgSyncRunRepository,
    PgUserRepository,
};
use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use uuid::Uuid;

async fn pool() -> PgPool {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must point to a PostgreSQL database for integration tests");
    let settings = Settings::from_lookup(|key: &str| match key {
        "DATABASE_URL" => Some(url.clone()),
        "AH_DATABASE_CONNECT_ATTEMPTS" => Some("3".to_owned()),
        "AH_DATABASE_MAX_CONNECTIONS" => Some("4".to_owned()),
        _ => None,
    })
    .expect("valid settings");
    let pool = database::connect(&settings.database)
        .await
        .expect("connects to PostgreSQL");
    database::migrate(&pool).await.expect("applies migrations");
    pool
}

fn unique(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::now_v7().simple())
}

fn provider() -> ProviderId {
    ProviderId::new("example").unwrap()
}

fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, hour, 0, 0).unwrap()
}

async fn new_user(pool: &PgPool) -> User {
    let email = EmailAddress::new(format!("{}@example.org", unique("player"))).unwrap();
    let user = User::new(email, "Player", Utc::now()).unwrap();
    PgUserRepository::new(pool.clone())
        .insert(&user, Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA"))
        .await
        .unwrap();
    user
}

async fn new_account(pool: &PgPool) -> GamingAccount {
    let user = new_user(pool).await;
    let account = GamingAccount::link(
        user.id,
        provider(),
        ExternalAccountId::new(unique("account")).unwrap(),
        AccountOwnership::PublicProfile,
        // PostgreSQL stores microseconds: fixed times keep round trips exact.
        at(7),
    );
    PgGamingAccountRepository::new(pool.clone())
        .insert(&account)
        .await
        .unwrap();
    account
}

fn summary(game: &ExternalGameId) -> ProviderGameSummary {
    ProviderGameSummary {
        game: ProviderGameRef {
            external_id: game.clone(),
        },
        title: "Example Quest".into(),
        platform: Field::Available("Game Boy Advance".into()),
        icon_url: Field::Available("https://media.example.org/icon.png".parse().unwrap()),
        cover_url: Field::Unavailable,
        playtime_minutes: Field::Available(125),
        last_played_at: Field::Available(at(20)),
        achievements_total: Field::Unavailable,
        achievements_unlocked: Field::Unavailable,
        completion_award: Field::Unsupported,
    }
}

fn achievement(id: &str, order: u32, points: Option<u64>) -> ProviderAchievement {
    ProviderAchievement {
        id: ExternalAchievementId::new(id).unwrap(),
        name: Field::Available(format!("Achievement {id}")),
        description: Field::Unavailable,
        icon_url: Field::Unavailable,
        locked_icon_url: Field::Unavailable,
        is_secret: Field::Available(false),
        score: points.map_or(Field::Unavailable, |points| {
            Field::Available(Score::new(
                ScoreKind::new(provider(), "points").unwrap(),
                points,
            ))
        }),
        trophy_grade: Field::Unsupported,
        category: Field::Unavailable,
        global_unlock_rate: Field::Available(Percentage::new(12.5).unwrap()),
        display_order: Field::Available(order),
        metadata: serde_json::json!({ "example": { "badge": id } }),
    }
}

fn unlock(id: &str, variant: UnlockVariant, when: Option<DateTime<Utc>>) -> ProviderUnlock {
    ProviderUnlock {
        achievement: ExternalAchievementId::new(id).unwrap(),
        variant,
        unlocked_at: when.map_or(Field::Unavailable, Field::Available),
    }
}

fn snapshot(
    game: &ExternalGameId,
    achievements: Vec<ProviderAchievement>,
    unlocks: Vec<ProviderUnlock>,
) -> GameAchievementsSnapshot {
    GameAchievementsSnapshot {
        game: ProviderGameRef {
            external_id: game.clone(),
        },
        achievements,
        unlocks,
        playtime_minutes: Field::Unsupported,
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn users_are_unique_by_email_regardless_of_case() {
    let pool = pool().await;
    let users = PgUserRepository::new(pool.clone());
    let user = new_user(&pool).await;

    let found = users.find_by_id(user.id).await.unwrap().unwrap();
    assert_eq!(found.email, user.email);
    assert_eq!(found.display_name, "Player");

    let shouting = EmailAddress::new(user.email.as_str().to_uppercase()).unwrap();
    assert_eq!(
        users.find_by_email(&shouting).await.unwrap().map(|u| u.id),
        Some(user.id)
    );

    let duplicate = User::new(shouting, "Copycat", Utc::now()).unwrap();
    assert_eq!(
        users.insert(&duplicate, None).await,
        Err(RepositoryError::Conflict("uq_users_email".into()))
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn gaming_accounts_round_trip_and_cannot_be_linked_twice() {
    let pool = pool().await;
    let accounts = PgGamingAccountRepository::new(pool.clone());
    let mut account = new_account(&pool).await;

    assert_eq!(
        accounts.find_by_id(account.id).await.unwrap().as_ref(),
        Some(&account)
    );

    let mut twin = account.clone();
    twin.id = Default::default();
    assert_eq!(
        accounts.insert(&twin).await,
        Err(RepositoryError::Conflict("uq_gaming_accounts_link".into()))
    );

    account.status = AccountStatus::NeedsAttention;
    account.display_name = Some("Retro Player".into());
    account.last_synced_at = Some(at(21));
    accounts.update(&account).await.unwrap();
    let listed = accounts.list_for_user(account.user_id).await.unwrap();
    assert_eq!(listed, vec![account.clone()]);

    accounts.delete(account.id).await.unwrap();
    assert_eq!(
        accounts.delete(account.id).await,
        Err(RepositoryError::NotFound)
    );
    assert_eq!(
        accounts.update(&account).await,
        Err(RepositoryError::NotFound)
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn snapshots_store_achievements_unlocks_and_progress() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let game_summary = summary(&game);

    let first = snapshot(
        &game,
        vec![
            achievement("a", 0, Some(10)),
            achievement("b", 1, Some(25)),
            achievement("c", 2, None),
        ],
        vec![
            unlock("a", UnlockVariant::Standard, Some(at(10))),
            unlock("a", UnlockVariant::Hardcore, None),
            unlock("b", UnlockVariant::Standard, Some(at(11))),
        ],
    );
    let stored = progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game_summary,
            achievements: &first,
            synced_at: at(12),
        })
        .await
        .unwrap();
    assert_eq!(stored.achievements_upserted, 3);
    assert_eq!(stored.unlocks_recorded, 3);
    assert_eq!(
        (stored.achievements_removed, stored.unlocks_revoked),
        (0, 0)
    );

    let library = progress.library(account.id).await.unwrap();
    assert_eq!(library.len(), 1);
    let (stored_game, record) = &library[0];
    assert_eq!(stored_game.id, stored.provider_game_id);
    assert_eq!(stored_game.title, "Example Quest");
    assert_eq!(stored_game.platform.as_deref(), Some("Game Boy Advance"));
    assert_eq!(
        stored_game.icon_url.as_deref(),
        Some("https://media.example.org/icon.png")
    );
    assert_eq!(
        (
            record.achievements_total,
            record.unlocked,
            record.hardcore_unlocked
        ),
        (3, 2, 1)
    );
    assert_eq!(record.playtime_minutes, Some(125));
    assert_eq!(record.last_played_at, Some(at(20)));
    assert_eq!(record.synced_at, Some(at(12)));

    let (achievements, unlocks) = progress
        .game_achievements(account.id, stored.provider_game_id)
        .await
        .unwrap();
    let ids: Vec<&str> = achievements
        .iter()
        .map(|a| a.external_id.as_str())
        .collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(achievements[0].score.as_ref().map(Score::value), Some(10));
    assert_eq!(achievements[2].score, None);
    assert_eq!(achievements[0].is_secret, Some(false));
    assert_eq!(
        achievements[0].global_unlock_rate.map(Percentage::value),
        Some(12.5)
    );
    assert_eq!(unlocks.len(), 3);
    assert!(
        unlocks
            .iter()
            .any(|u| u.variant == UnlockVariant::Hardcore && u.unlocked_at.is_none())
    );

    // The provider drops "c" and no longer reports the unlock of "b".
    let second = snapshot(
        &game,
        vec![achievement("a", 0, Some(10)), achievement("b", 1, Some(25))],
        vec![
            unlock("a", UnlockVariant::Standard, Some(at(10))),
            unlock("a", UnlockVariant::Hardcore, None),
        ],
    );
    let stored_again = progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game_summary,
            achievements: &second,
            synced_at: at(13),
        })
        .await
        .unwrap();
    assert_eq!(stored_again.provider_game_id, stored.provider_game_id);
    assert_eq!(stored_again.achievements_removed, 1);
    assert_eq!(stored_again.unlocks_revoked, 1);

    let (_, record) = &progress.library(account.id).await.unwrap()[0];
    assert_eq!(
        (
            record.achievements_total,
            record.unlocked,
            record.hardcore_unlocked
        ),
        (2, 1, 1)
    );
    let (achievements, _) = progress
        .game_achievements(account.id, stored.provider_game_id)
        .await
        .unwrap();
    let removed: Vec<&str> = achievements
        .iter()
        .filter(|a| a.removed_at.is_some())
        .map(|a| a.external_id.as_str())
        .collect();
    assert_eq!(removed, ["c"], "removed achievements are kept as history");
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn awards_are_replaced_while_play_times_no_longer_reported_are_kept() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let achievements = snapshot(&game, vec![achievement("a", 0, None)], Vec::new());
    let store = |summary: ProviderGameSummary, synced_at| {
        let progress = &progress;
        let achievements = &achievements;
        let account = &account;
        async move {
            progress
                .store_game_snapshot(GameSnapshot {
                    account_id: account.id,
                    provider: &account.provider,
                    game: &summary,
                    achievements,
                    synced_at,
                })
                .await
                .unwrap();
            progress.library(account.id).await.unwrap()[0].1
        }
    };

    let mastered = CompletionAward {
        kind: AwardKind::Mastered,
        awarded_at: Some(at(9)),
    };
    let record = store(
        ProviderGameSummary {
            completion_award: Field::Available(mastered),
            ..summary(&game)
        },
        at(12),
    )
    .await;
    assert_eq!(record.completion_award, Some(mastered));

    // The provider no longer reports the last play time and playtime (RetroAchievements: not a
    // recent game any more), and took the award back.
    let record = store(
        ProviderGameSummary {
            playtime_minutes: Field::Unsupported,
            last_played_at: Field::Unavailable,
            completion_award: Field::Unavailable,
            ..summary(&game)
        },
        at(13),
    )
    .await;
    assert_eq!(record.completion_award, None);
    assert_eq!(record.last_played_at, Some(at(20)), "kept");
    assert_eq!(record.playtime_minutes, Some(125), "kept");

    let invalid = sqlx::query(
        "UPDATE game_progress SET completion_award = 'platinum' WHERE gaming_account_id = $1",
    )
    .bind(account.id.as_uuid())
    .execute(&pool)
    .await;
    assert!(invalid.is_err(), "unknown award kinds are refused");
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn the_catalog_is_shared_while_progress_stays_per_account() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let alice = new_account(&pool).await;
    let bob = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let game_summary = summary(&game);
    let achievements = vec![achievement("a", 0, Some(5)), achievement("b", 1, Some(5))];

    let for_alice = snapshot(
        &game,
        achievements.clone(),
        vec![unlock("a", UnlockVariant::Standard, Some(at(9)))],
    );
    let for_bob = snapshot(&game, achievements, vec![]);

    let alice_game = progress
        .store_game_snapshot(GameSnapshot {
            account_id: alice.id,
            provider: &alice.provider,
            game: &game_summary,
            achievements: &for_alice,
            synced_at: at(12),
        })
        .await
        .unwrap()
        .provider_game_id;
    let bob_game = progress
        .store_game_snapshot(GameSnapshot {
            account_id: bob.id,
            provider: &bob.provider,
            game: &game_summary,
            achievements: &for_bob,
            synced_at: at(12),
        })
        .await
        .unwrap()
        .provider_game_id;

    assert_eq!(alice_game, bob_game);
    assert_eq!(progress.library(alice.id).await.unwrap()[0].1.unlocked, 1);
    assert_eq!(progress.library(bob.id).await.unwrap()[0].1.unlocked, 0);
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn invalid_snapshots_are_rolled_back() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let game_summary = summary(&game);
    let invalid = snapshot(
        &game,
        vec![achievement("a", 0, None)],
        vec![unlock("ghost", UnlockVariant::Standard, None)],
    );

    let result = progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game_summary,
            achievements: &invalid,
            synced_at: at(12),
        })
        .await;

    assert!(matches!(result, Err(RepositoryError::Invalid(_))));
    assert!(progress.library(account.id).await.unwrap().is_empty());
    let games: i64 =
        sqlx::query_scalar("SELECT count(*) FROM provider_games WHERE external_game_id = $1")
            .bind(game.as_str())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(games, 0, "the whole transaction was rolled back");
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn only_one_sync_runs_at_a_time_per_account() {
    let pool = pool().await;
    let runs = PgSyncRunRepository::new(pool.clone());
    let account = new_account(&pool).await;

    let mut first = SyncRun::start(account.id, SyncTrigger::Manual, SyncMode::Full, at(8));
    runs.start(&first).await.unwrap();

    let parallel = SyncRun::start(
        account.id,
        SyncTrigger::Scheduled,
        SyncMode::Incremental,
        at(8),
    );
    assert_eq!(
        runs.start(&parallel).await,
        Err(RepositoryError::Conflict("uq_sync_runs_one_running".into()))
    );

    let stats = SyncStats {
        games_synced: 4,
        achievements_upserted: 40,
        unlocks_recorded: 12,
        api_calls: 9,
    };
    first
        .finish(
            SyncStatus::Succeeded,
            stats,
            None,
            at(8) + TimeDelta::minutes(2),
        )
        .unwrap();
    runs.finish(&first).await.unwrap();
    assert_eq!(runs.finish(&first).await, Err(RepositoryError::NotFound));

    let mut second = SyncRun::start(
        account.id,
        SyncTrigger::Scheduled,
        SyncMode::Incremental,
        at(9),
    );
    runs.start(&second).await.unwrap();
    second
        .finish(
            SyncStatus::Failed,
            SyncStats::default(),
            Some(SyncFailure {
                kind: "rate_limited".into(),
                message: "rate limited by the provider".into(),
            }),
            at(9) + TimeDelta::seconds(30),
        )
        .unwrap();
    runs.finish(&second).await.unwrap();

    let recent = runs.recent(account.id, 10).await.unwrap();
    assert_eq!(recent, vec![second, first]);
    assert_eq!(runs.recent(account.id, 1).await.unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn unlinking_an_account_removes_its_data_but_keeps_the_catalog() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let accounts = PgGamingAccountRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let game_summary = summary(&game);
    let data = snapshot(
        &game,
        vec![achievement("a", 0, None)],
        vec![unlock("a", UnlockVariant::Standard, None)],
    );
    let stored = progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game_summary,
            achievements: &data,
            synced_at: at(12),
        })
        .await
        .unwrap();
    let run = SyncRun::start(account.id, SyncTrigger::Manual, SyncMode::Full, at(12));
    PgSyncRunRepository::new(pool.clone())
        .start(&run)
        .await
        .unwrap();

    accounts.delete(account.id).await.unwrap();

    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .bind(account.id.as_uuid())
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(
        count("SELECT count(*) FROM user_achievements WHERE gaming_account_id = $1").await,
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM game_progress WHERE gaming_account_id = $1").await,
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM sync_runs WHERE gaming_account_id = $1").await,
        0
    );
    let achievements: i64 =
        sqlx::query_scalar("SELECT count(*) FROM achievements WHERE provider_game_id = $1")
            .bind(stored.provider_game_id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(achievements, 1, "the shared catalog stays");
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn credentials_are_stored_encrypted_and_bound_to_their_account() {
    let pool = pool().await;
    let accounts = Arc::new(PgGamingAccountRepository::new(pool.clone()));
    let settings = Settings::from_lookup(|key: &str| match key {
        "DATABASE_URL" => Some("postgres://unused@localhost/unused".to_owned()),
        "AH_ENCRYPTION_KEY" => Some("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".to_owned()),
        _ => None,
    })
    .unwrap();
    let vault = CredentialVault::new(
        Arc::new(AesGcmCipher::new(&settings.encryption)),
        accounts.clone(),
    );
    let account = new_account(&pool).await;
    let other = new_account(&pool).await;

    assert!(vault.load(account.id).await.unwrap().is_none());
    vault
        .store(
            account.id,
            &SecretString::from("my-ra-web-api-key".to_owned()),
        )
        .await
        .unwrap();

    let raw: Vec<u8> =
        sqlx::query_scalar("SELECT credential_ciphertext FROM gaming_accounts WHERE id = $1")
            .bind(account.id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !raw.windows(17).any(|window| window == b"my-ra-web-api-key"),
        "stored as ciphertext"
    );
    assert_eq!(
        vault
            .load(account.id)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "my-ra-web-api-key"
    );

    // Copying the ciphertext to another account does not make it readable there.
    let stolen = accounts.credential(account.id).await.unwrap().unwrap();
    accounts
        .set_credential(other.id, Some(&stolen))
        .await
        .unwrap();
    assert!(vault.load(other.id).await.is_err());

    vault.clear(account.id).await.unwrap();
    assert!(vault.load(account.id).await.unwrap().is_none());
    assert_eq!(
        accounts.credential(Default::default()).await,
        Err(RepositoryError::NotFound)
    );
}

fn test_provider() -> ProviderId {
    ProviderId::new(format!(
        "cfg-{}",
        &Uuid::now_v7().simple().to_string()[..24]
    ))
    .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn provider_overrides_round_trip() {
    let pool = pool().await;
    let repository = PgProviderConfigRepository::new(pool.clone());
    let provider = test_provider();
    assert_eq!(repository.get(&provider).await.unwrap(), None);

    let mut overrides = ProviderConfigOverrides {
        provider: provider.clone(),
        enabled: false,
        sync_interval: Some(Duration::from_secs(90 * 60)),
        rate_limit: Some(RateLimitPolicy::per_second(2).with_daily_cap(50_000)),
    };
    repository.upsert(&overrides).await.unwrap();
    assert_eq!(
        repository.get(&provider).await.unwrap().as_ref(),
        Some(&overrides)
    );

    overrides.enabled = true;
    overrides.rate_limit = None;
    overrides.sync_interval = None;
    repository.upsert(&overrides).await.unwrap();
    assert_eq!(
        repository.get(&provider).await.unwrap().as_ref(),
        Some(&overrides)
    );
    assert!(repository.list().await.unwrap().contains(&overrides));
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn the_database_rejects_too_frequent_syncs() {
    let pool = pool().await;
    let repository = PgProviderConfigRepository::new(pool.clone());
    let overrides = ProviderConfigOverrides {
        provider: test_provider(),
        enabled: true,
        sync_interval: Some(Duration::from_secs(5 * 60)),
        rate_limit: None,
    };
    assert_eq!(
        repository.upsert(&overrides).await,
        Err(RepositoryError::Invalid(
            "ck_provider_configurations_interval".into()
        ))
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn users_keep_their_role_and_password_hash() {
    let pool = pool().await;
    let users = PgUserRepository::new(pool.clone());
    let email = EmailAddress::new(format!("{}@example.org", unique("admin"))).unwrap();
    let mut admin = User::new(email.clone(), "Admin", at(7)).unwrap();
    admin.role = ah_application::domain::UserRole::Admin;
    users
        .insert(&admin, Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA"))
        .await
        .unwrap();

    let (found, hash) = users.find_for_login(&email).await.unwrap().unwrap();
    assert_eq!(found, admin);
    assert_eq!(
        hash.as_deref(),
        Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA")
    );
    assert!(users.count().await.unwrap() >= 1);
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn sessions_are_found_by_token_hash_and_expire() {
    let pool = pool().await;
    let sessions = PgSessionRepository::new(pool.clone());
    let user = new_user(&pool).await;
    let policy = ah_application::domain::SessionPolicy::DEFAULT;
    let session = ah_application::domain::Session::start(
        user.id,
        &policy,
        at(8),
        Some("203.0.113.7".into()),
        Some("Firefox".into()),
    );
    let hash = Uuid::now_v7().as_bytes().repeat(2);
    sessions.insert(&session, &hash).await.unwrap();

    assert_eq!(
        sessions.find_by_token_hash(&hash).await.unwrap(),
        Some(session.clone())
    );
    assert_eq!(sessions.find_by_token_hash(&[0; 32]).await.unwrap(), None);

    sessions.touch(session.id, at(9)).await.unwrap();
    let touched = sessions.find_by_token_hash(&hash).await.unwrap().unwrap();
    assert_eq!(touched.last_seen_at, at(9));

    // Idle since before the cutoff: deleted.
    let removed = sessions
        .delete_expired(at(10), at(9) + TimeDelta::seconds(1))
        .await
        .unwrap();
    assert!(removed >= 1);
    assert_eq!(sessions.find_by_token_hash(&hash).await.unwrap(), None);
    assert_eq!(
        sessions.delete(session.id).await,
        Err(RepositoryError::NotFound)
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn audit_events_round_trip() {
    use ah_application::domain::{AuditAction, AuditEvent};

    let pool = pool().await;
    let audit = PgAuditLog::new(pool.clone());
    let user = new_user(&pool).await;
    let marker = unique("marker");
    let event = AuditEvent::new(AuditAction::LoginFailed, Utc::now() + TimeDelta::days(3650))
        .with_actor(user.id)
        .with_target("user", user.id.to_string())
        .with_client(Some("203.0.113.7".into()), Some("Firefox".into()))
        .with_metadata("reason", "wrong_password")
        .with_metadata("marker", marker.clone());
    audit.record(&event).await.unwrap();

    let recent = audit.recent(5).await.unwrap();
    let stored = recent
        .iter()
        .find(|stored| stored.metadata.get("marker") == Some(&marker))
        .expect("the event is listed among the newest");
    assert_eq!(stored.action, AuditAction::LoginFailed);
    assert_eq!(stored.actor, Some(user.id));
    assert_eq!(stored.metadata["reason"], "wrong_password");
    assert_eq!(stored.ip.as_deref(), Some("203.0.113.7"));
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn link_attempts_are_single_use_and_bound_to_their_user() {
    use ah_application::domain::{LinkAttemptId, ProviderId};
    use ah_application::persistence::{LinkAttempt, LinkAttemptRepository};

    let pool = pool().await;
    let attempts = PgLinkAttemptRepository::new(pool.clone());
    let (owner, other) = (new_user(&pool).await, new_user(&pool).await);
    let steam = ProviderId::new("steam").unwrap();
    let attempt = LinkAttempt {
        id: LinkAttemptId::new(),
        user_id: owner.id,
        provider: steam.clone(),
        callback_url: url::Url::parse("http://localhost:3000/accounts/link/steam/callback")
            .unwrap(),
        created_at: at(8),
        expires_at: at(8) + TimeDelta::minutes(10),
    };
    let hash = Uuid::now_v7().as_bytes().repeat(2);
    attempts.insert(&attempt, &hash).await.unwrap();

    assert_eq!(
        attempts.take(other.id, &steam, &hash).await.unwrap(),
        None,
        "another user"
    );
    assert_eq!(
        attempts.take(owner.id, &steam, &hash).await.unwrap(),
        Some(attempt)
    );
    assert_eq!(
        attempts.take(owner.id, &steam, &hash).await.unwrap(),
        None,
        "single use"
    );

    let expired = LinkAttempt {
        id: LinkAttemptId::new(),
        user_id: owner.id,
        provider: steam.clone(),
        callback_url: url::Url::parse("http://localhost:3000/accounts/link/steam/callback")
            .unwrap(),
        created_at: at(1),
        expires_at: at(1) + TimeDelta::minutes(10),
    };
    let expired_hash = Uuid::now_v7().as_bytes().repeat(2);
    attempts.insert(&expired, &expired_hash).await.unwrap();
    assert!(attempts.delete_expired(at(2)).await.unwrap() >= 1);
    assert_eq!(
        attempts
            .take(owner.id, &steam, &expired_hash)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn the_sync_queue_dedupes_leases_and_retries() {
    use ah_application::domain::SyncTrigger;
    use ah_application::persistence::{SyncJobRepository, SyncJobStatus};

    let pool = pool().await;
    let jobs = PgSyncJobRepository::new(pool.clone());
    let account = new_account(&pool).await;
    // Long before any other test's job: claims at this time only see this test's job.
    let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2000, 1, 1, 0, 0, 0).unwrap();

    let scheduled = jobs
        .enqueue(
            account.id,
            SyncTrigger::Scheduled,
            now + TimeDelta::minutes(30),
            now,
        )
        .await
        .unwrap();
    let manual = jobs
        .enqueue(account.id, SyncTrigger::Manual, now, now)
        .await
        .unwrap();
    assert_eq!(manual.id, scheduled.id, "one job per account");
    assert_eq!(manual.trigger, SyncTrigger::Manual);
    assert_eq!(
        manual.run_after.timestamp_micros(),
        now.timestamp_micros(),
        "moved earlier"
    );

    let claimed = jobs
        .claim(now, now + TimeDelta::minutes(15))
        .await
        .unwrap()
        .expect("the job is claimed");
    assert_eq!(claimed.account_id, account.id);
    assert_eq!(
        jobs.claim(now, now + TimeDelta::minutes(15)).await.unwrap(),
        None,
        "a claimed job is not handed out twice"
    );
    assert_eq!(claimed.status, SyncJobStatus::Running);
    assert_eq!(claimed.attempts, 1);

    let joined = jobs
        .enqueue(account.id, SyncTrigger::Manual, now, now)
        .await
        .unwrap();
    assert_eq!(
        joined.status,
        SyncJobStatus::Running,
        "a running job is joined, not reset"
    );

    // A worker that dies leaves the lease to expire: the job can be claimed again.
    let later = now + TimeDelta::minutes(16);
    let reclaimed = jobs
        .claim(later, later + TimeDelta::minutes(15))
        .await
        .unwrap()
        .expect("the expired lease frees the job");
    assert_eq!(reclaimed.id, claimed.id);
    assert_eq!(reclaimed.attempts, 2);

    jobs.reschedule(
        reclaimed.id,
        later + TimeDelta::hours(1),
        "rate limited",
        later,
    )
    .await
    .unwrap();
    let listed = jobs.for_accounts(&[account.id]).await.unwrap();
    assert_eq!(listed[0].status, SyncJobStatus::Queued);
    assert_eq!(listed[0].last_error.as_deref(), Some("rate limited"));

    jobs.complete(reclaimed.id).await.unwrap();
    assert!(jobs.for_accounts(&[account.id]).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn due_accounts_are_queued_once() {
    use ah_application::domain::{SyncMode, SyncRun, SyncStatus, SyncTrigger};
    use ah_application::persistence::{SyncJobRepository, SyncRunRepository};

    let pool = pool().await;
    let jobs = PgSyncJobRepository::new(pool.clone());
    let runs = PgSyncRunRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let steam = account.provider.clone();
    let now = Utc::now();

    // A run started after the cutoff: not due yet.
    let mut run = SyncRun::start(
        account.id,
        SyncTrigger::Scheduled,
        SyncMode::Full,
        now - TimeDelta::hours(1),
    );
    runs.start(&run).await.unwrap();
    run.finish(SyncStatus::Succeeded, Default::default(), None, now)
        .unwrap();
    runs.finish(&run).await.unwrap();
    assert_eq!(
        runs.latest_full(account.id)
            .await
            .unwrap()
            .map(|t| t.timestamp()),
        Some(run.started_at.timestamp())
    );

    jobs.enqueue_due(&steam, now - TimeDelta::hours(6), now)
        .await
        .unwrap();
    assert!(jobs.for_accounts(&[account.id]).await.unwrap().is_empty());

    // Past the interval: queued, and only once.
    jobs.enqueue_due(&steam, now + TimeDelta::minutes(1), now)
        .await
        .unwrap();
    jobs.enqueue_due(&steam, now + TimeDelta::minutes(1), now)
        .await
        .unwrap();
    let queued = jobs.for_accounts(&[account.id]).await.unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].trigger, SyncTrigger::Scheduled);
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn interrupted_runs_can_be_closed() {
    use ah_application::domain::{SyncMode, SyncRun, SyncStatus, SyncTrigger};
    use ah_application::persistence::SyncRunRepository;

    let pool = pool().await;
    let runs = PgSyncRunRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let run = SyncRun::start(account.id, SyncTrigger::Manual, SyncMode::Full, at(8));
    runs.start(&run).await.unwrap();

    assert_eq!(runs.abandon_running(account.id, at(9)).await.unwrap(), 1);
    let closed = runs.recent(account.id, 1).await.unwrap().remove(0);
    assert_eq!(closed.status, SyncStatus::Failed);
    assert_eq!(closed.failure.unwrap().kind, "interrupted");
    assert_eq!(
        runs.latest_full(account.id).await.unwrap(),
        None,
        "failed runs are not full syncs"
    );

    let next = SyncRun::start(account.id, SyncTrigger::Manual, SyncMode::Full, at(10));
    runs.start(&next).await.expect("a new run can start");
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn recent_unlocks_are_newest_first_with_their_game() {
    let pool = pool().await;
    let progress = PgProgressRepository::new(pool.clone());
    let account = new_account(&pool).await;
    let other = new_account(&pool).await;
    let game = ExternalGameId::new(unique("game")).unwrap();
    let game_summary = summary(&game);
    let unlocks = snapshot(
        &game,
        vec![
            achievement("a", 0, None),
            achievement("b", 1, None),
            achievement("c", 2, None),
        ],
        vec![
            unlock("a", UnlockVariant::Standard, Some(at(10))),
            unlock("b", UnlockVariant::Standard, Some(at(14))),
            // The same unlock in hardcore mode: listed once.
            unlock("b", UnlockVariant::Hardcore, Some(at(14))),
            // Unlocked at an unknown time: not in a "latest" list.
            unlock("c", UnlockVariant::Standard, None),
        ],
    );
    progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game_summary,
            achievements: &unlocks,
            synced_at: at(15),
        })
        .await
        .unwrap();

    let recent = progress.recent_unlocks(&[account.id], 10).await.unwrap();
    let names: Vec<_> = recent
        .iter()
        .map(|unlock| unlock.achievement_name.clone().unwrap())
        .collect();
    assert_eq!(names, vec!["Achievement b", "Achievement a"]);
    assert_eq!(recent[0].game_title, "Example Quest");
    assert_eq!(recent[0].unlocked_at, at(14));
    assert_eq!(
        progress
            .recent_unlocks(&[account.id], 1)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        progress
            .recent_unlocks(&[other.id], 10)
            .await
            .unwrap()
            .is_empty(),
        "per account"
    );
}
