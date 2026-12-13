//! Use cases around synchronized game data.
//!
//! * [`SnapshotService`] stores what a provider returned for one game, after checking it against
//!   the provider contract. Invalid data is rejected and nothing is stored.
//! * [`ProgressQueries`] reads a library or a game's achievements back, turning stored `NULL`s
//!   into explicit `Field` states with the provider's capabilities.

use std::sync::Arc;

use ah_domain::{
    Achievement, CollectionMapping, ExternalGameId, GameProgress, GamingAccount, GamingAccountId,
    ProviderGame, ProviderGameId, ProviderId, Unlock, User,
};
use ah_provider_sdk::ContractViolation;
use ah_provider_sdk::contract::{check_achievements_snapshot, check_game_summary};
use ah_provider_sdk::model::{GameAchievementsSnapshot, ProviderGameSummary};
use chrono::{DateTime, Utc};

use crate::collections::{CollectionCatalog, CollectionView, split};
use crate::persistence::{
    GameSnapshot, GamingAccountRepository, ProgressRepository, RecentUnlockRecord, RepositoryError,
    StoredSnapshot,
};
use crate::providers::{ProviderRegistry, field_support};

/// Why a snapshot was not stored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error("unknown provider {0}")]
    UnknownProvider(ProviderId),
    #[error("the achievements are for game {snapshot}, the library entry is for {summary}")]
    GameMismatch { summary: String, snapshot: String },
    #[error("the snapshot breaks the provider contract: {details}")]
    ContractViolations {
        details: String,
        violations: Vec<ContractViolation>,
    },
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// Stores validated game snapshots.
pub struct SnapshotService {
    registry: Arc<ProviderRegistry>,
    progress: Arc<dyn ProgressRepository>,
}

impl SnapshotService {
    pub fn new(registry: Arc<ProviderRegistry>, progress: Arc<dyn ProgressRepository>) -> Self {
        Self { registry, progress }
    }

    /// Validates one game's snapshot against the provider contract and stores it atomically.
    pub async fn store(
        &self,
        account: &GamingAccount,
        game: &ProviderGameSummary,
        achievements: &GameAchievementsSnapshot,
        now: DateTime<Utc>,
    ) -> Result<StoredSnapshot, SnapshotError> {
        let descriptor = self
            .registry
            .descriptor(&account.provider)
            .ok_or_else(|| SnapshotError::UnknownProvider(account.provider.clone()))?;

        if game.game != achievements.game {
            return Err(SnapshotError::GameMismatch {
                summary: game.game.external_id.to_string(),
                snapshot: achievements.game.external_id.to_string(),
            });
        }

        let mut violations = check_game_summary(descriptor, game);
        violations.extend(check_achievements_snapshot(descriptor, achievements, now));
        if !violations.is_empty() {
            return Err(SnapshotError::ContractViolations {
                details: violations
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
                violations,
            });
        }

        // Some providers report playtime per game, with the achievements, not in the library.
        let merged;
        let game = if game.playtime_minutes.value().is_none()
            && achievements.playtime_minutes.value().is_some()
        {
            merged = ProviderGameSummary {
                playtime_minutes: achievements.playtime_minutes.clone(),
                ..game.clone()
            };
            &merged
        } else {
            game
        };

        let stored = self
            .progress
            .store_game_snapshot(GameSnapshot {
                account_id: account.id,
                provider: &account.provider,
                game,
                achievements,
                synced_at: now,
            })
            .await?;
        Ok(stored)
    }
}

/// Why a query failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    #[error("gaming account not found")]
    AccountNotFound,
    #[error("game not found")]
    GameNotFound,
    #[error("unknown provider {0}")]
    UnknownProvider(ProviderId),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// A game in an account's library with its progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub game: ProviderGame,
    pub progress: GameProgress,
}

/// An achievement and the account's unlocks of it (standard and, where supported, hardcore).
#[derive(Debug, Clone, PartialEq)]
pub struct AchievementWithUnlocks {
    pub achievement: Achievement,
    pub unlocks: Vec<Unlock>,
}

/// A game of one of the user's accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserGame {
    pub account: GamingAccount,
    pub entry: LibraryEntry,
}

/// A game with its achievements and the account's unlocks.
#[derive(Debug, Clone, PartialEq)]
pub struct GameDetail {
    pub account: GamingAccount,
    pub entry: LibraryEntry,
    pub achievements: Vec<AchievementWithUnlocks>,
    /// The split into the games it bundles, when the game is a synchronized collection.
    pub collection: Option<CollectionView>,
}

/// Totals over the user's synchronized games. Achievement counts only include games whose
/// achievements were synchronized; scores of different providers are never added up. A
/// collection counts as one game, as the provider lists it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibrarySummary {
    pub accounts: u32,
    pub games: u32,
    /// Games with recorded playtime.
    pub games_played: u32,
    pub games_with_achievements: u32,
    /// Games with every achievement unlocked.
    pub perfect_games: u32,
    pub achievements_total: u32,
    pub achievements_unlocked: u32,
    pub playtime_minutes: u64,
    pub recent_unlocks: Vec<RecentUnlockRecord>,
}

/// Reads synchronized data back into the domain view.
pub struct ProgressQueries {
    registry: Arc<ProviderRegistry>,
    accounts: Arc<dyn GamingAccountRepository>,
    progress: Arc<dyn ProgressRepository>,
    collections: Arc<CollectionCatalog>,
}

impl ProgressQueries {
    /// Splits the known collections with these mappings.
    #[must_use]
    pub fn with_collections(mut self, collections: Arc<CollectionCatalog>) -> Self {
        self.collections = collections;
        self
    }

    /// The mapping of a provider game, if it is a known collection.
    pub fn mapping(
        &self,
        provider: &ProviderId,
        game: &ExternalGameId,
    ) -> Option<&CollectionMapping> {
        self.collections.get(provider, game)
    }

    pub fn new(
        registry: Arc<ProviderRegistry>,
        accounts: Arc<dyn GamingAccountRepository>,
        progress: Arc<dyn ProgressRepository>,
    ) -> Self {
        Self {
            registry,
            accounts,
            progress,
            collections: Arc::new(CollectionCatalog::default()),
        }
    }

    async fn account(
        &self,
        account_id: GamingAccountId,
    ) -> Result<(GamingAccount, ah_domain::FieldSupport), QueryError> {
        let account = self
            .accounts
            .find_by_id(account_id)
            .await?
            .ok_or(QueryError::AccountNotFound)?;
        let descriptor = self
            .registry
            .descriptor(&account.provider)
            .ok_or_else(|| QueryError::UnknownProvider(account.provider.clone()))?;
        let support = field_support(descriptor);
        Ok((account, support))
    }

    /// The account's games with their progress.
    pub async fn library(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Vec<LibraryEntry>, QueryError> {
        let (account, support) = self.account(account_id).await?;
        let rows = self.progress.library(account.id).await?;
        Ok(rows
            .into_iter()
            .map(|(game, record)| LibraryEntry {
                game,
                progress: GameProgress::resolve(record, &support),
            })
            .collect())
    }

    /// The user's account `account_id`, or `AccountNotFound` (also for someone else's).
    async fn owned(
        &self,
        user: &User,
        account_id: GamingAccountId,
    ) -> Result<GamingAccount, QueryError> {
        self.accounts
            .find_by_id(account_id)
            .await?
            .filter(|account| account.user_id == user.id)
            .ok_or(QueryError::AccountNotFound)
    }

    /// Every game of the user's accounts, most recently played first within each account.
    pub async fn user_library(&self, user: &User) -> Result<Vec<UserGame>, QueryError> {
        let mut games = Vec::new();
        for account in self.accounts.list_for_user(user.id).await? {
            for entry in self.library(account.id).await? {
                games.push(UserGame {
                    account: account.clone(),
                    entry,
                });
            }
        }
        Ok(games)
    }

    /// One game of one of the user's accounts, with its achievements.
    pub async fn user_game(
        &self,
        user: &User,
        account_id: GamingAccountId,
        provider_game_id: ProviderGameId,
    ) -> Result<GameDetail, QueryError> {
        let account = self.owned(user, account_id).await?;
        let entry = self
            .library(account.id)
            .await?
            .into_iter()
            .find(|entry| entry.game.id == provider_game_id)
            .ok_or(QueryError::GameNotFound)?;
        let achievements = self.game_achievements(account.id, provider_game_id).await?;
        let collection = self
            .collections
            .get(&entry.game.provider, &entry.game.external_id)
            .filter(|_| entry.progress.synced_at.is_some())
            .map(|mapping| split(mapping, &achievements));
        Ok(GameDetail {
            account,
            entry,
            achievements,
            collection,
        })
    }

    /// Totals over the user's games and the latest `recent` unlocks.
    pub async fn summary(&self, user: &User, recent: u32) -> Result<LibrarySummary, QueryError> {
        let accounts = self.accounts.list_for_user(user.id).await?;
        let mut summary = LibrarySummary {
            accounts: u32::try_from(accounts.len()).unwrap_or(u32::MAX),
            ..LibrarySummary::default()
        };
        for account in &accounts {
            for entry in self.library(account.id).await? {
                let progress = &entry.progress;
                summary.games += 1;
                if let Some(minutes) = progress.playtime_minutes.value() {
                    summary.playtime_minutes += minutes;
                    if *minutes > 0 {
                        summary.games_played += 1;
                    }
                }
                if let (Some(&total), Some(&unlocked)) = (
                    progress.achievements_total.value(),
                    progress.unlocked.value(),
                ) {
                    if total > 0 {
                        summary.games_with_achievements += 1;
                        summary.achievements_total += total;
                        summary.achievements_unlocked += unlocked.min(total);
                        if unlocked >= total {
                            summary.perfect_games += 1;
                        }
                    }
                }
            }
        }
        let ids: Vec<_> = accounts.iter().map(|account| account.id).collect();
        summary.recent_unlocks = self.progress.recent_unlocks(&ids, recent).await?;
        Ok(summary)
    }

    /// One game's achievements with the account's unlocks.
    pub async fn game_achievements(
        &self,
        account_id: GamingAccountId,
        provider_game_id: ProviderGameId,
    ) -> Result<Vec<AchievementWithUnlocks>, QueryError> {
        let (account, support) = self.account(account_id).await?;
        let (achievements, unlocks) = self
            .progress
            .game_achievements(account.id, provider_game_id)
            .await?;
        Ok(achievements
            .into_iter()
            .map(|record| {
                let id = record.id;
                AchievementWithUnlocks {
                    achievement: Achievement::resolve(record, &support),
                    unlocks: unlocks
                        .iter()
                        .filter(|unlock| unlock.achievement_id == id)
                        .map(|unlock| Unlock::resolve(*unlock, &support))
                        .collect(),
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use ah_domain::{
        AccountOwnership, AchievementId, AchievementRecord, ExternalAccountId,
        ExternalAchievementId, ExternalGameId, Field, GameProgressRecord, Score, ScoreKind,
        UnlockRecord, UnlockVariant, UserId,
    };
    use ah_provider_sdk::model::{ProviderAchievement, ProviderGameRef, ProviderUnlock};
    use ah_provider_sdk::{AuthMethod, Capability, IntegrationStatus, ProviderDescriptor};
    use async_trait::async_trait;

    use super::*;

    fn provider() -> ProviderId {
        ProviderId::new("example").unwrap()
    }

    fn registry() -> Arc<ProviderRegistry> {
        let descriptor = ProviderDescriptor::new(
            provider(),
            "Example",
            IntegrationStatus::Planned,
            "Test provider.",
        )
        .with_auth_methods([AuthMethod::PublicProfile])
        .with_capabilities([
            Capability::AchievementSchema,
            Capability::AchievementProgress,
            Capability::UnlockTimestamps,
            Capability::AchievementPoints,
            Capability::HardcoreMode,
        ])
        .with_metric(ScoreKind::new(provider(), "points").unwrap(), "Points");
        Arc::new(
            ProviderRegistry::builder()
                .descriptor(descriptor)
                .build()
                .unwrap(),
        )
    }

    fn account() -> GamingAccount {
        GamingAccount::link(
            UserId::new(),
            provider(),
            ExternalAccountId::new("player").unwrap(),
            AccountOwnership::PublicProfile,
            Utc::now(),
        )
    }

    fn game_ref() -> ProviderGameRef {
        ProviderGameRef {
            external_id: ExternalGameId::new("42").unwrap(),
        }
    }

    fn summary() -> ProviderGameSummary {
        ProviderGameSummary {
            game: game_ref(),
            title: "Example Quest".into(),
            platform: Field::Available("Game Boy".into()),
            icon_url: Field::Unavailable,
            cover_url: Field::Unavailable,
            playtime_minutes: Field::Unsupported,
            last_played_at: Field::Unsupported,
            achievements_total: Field::Unavailable,
            achievements_unlocked: Field::Unavailable,
            completion_award: Field::Unsupported,
        }
    }

    fn snapshot() -> GameAchievementsSnapshot {
        GameAchievementsSnapshot {
            game: game_ref(),
            achievements: vec![ProviderAchievement {
                id: ExternalAchievementId::new("first").unwrap(),
                name: Field::Available("First".into()),
                description: Field::Unavailable,
                icon_url: Field::Unavailable,
                locked_icon_url: Field::Unavailable,
                is_secret: Field::Unsupported,
                score: Field::Available(Score::new(
                    ScoreKind::new(provider(), "points").unwrap(),
                    5,
                )),
                trophy_grade: Field::Unsupported,
                category: Field::Unavailable,
                global_unlock_rate: Field::Unsupported,
                display_order: Field::Available(0),
                metadata: serde_json::Value::Null,
            }],
            unlocks: vec![ProviderUnlock {
                achievement: ExternalAchievementId::new("first").unwrap(),
                variant: UnlockVariant::Hardcore,
                unlocked_at: Field::Unavailable,
            }],
            playtime_minutes: Field::Unsupported,
        }
    }

    #[derive(Default)]
    struct FakeProgress {
        stored: Mutex<u32>,
        records: Mutex<Option<(AchievementRecord, UnlockRecord)>>,
    }

    #[async_trait]
    impl ProgressRepository for FakeProgress {
        async fn recent_unlocks(
            &self,
            _: &[GamingAccountId],
            _: u32,
        ) -> Result<Vec<RecentUnlockRecord>, RepositoryError> {
            Ok(Vec::new())
        }

        async fn store_game_snapshot(
            &self,
            snapshot: GameSnapshot<'_>,
        ) -> Result<StoredSnapshot, RepositoryError> {
            *self.stored.lock().unwrap() += 1;
            Ok(StoredSnapshot {
                provider_game_id: ProviderGameId::new(),
                achievements_upserted: snapshot.achievements.achievements.len() as u32,
                achievements_removed: 0,
                unlocks_recorded: snapshot.achievements.unlocks.len() as u32,
                unlocks_revoked: 0,
            })
        }

        async fn library(
            &self,
            account_id: GamingAccountId,
        ) -> Result<Vec<(ProviderGame, GameProgressRecord)>, RepositoryError> {
            let game = ProviderGame {
                id: ProviderGameId::new(),
                provider: provider(),
                external_id: ExternalGameId::new("42").unwrap(),
                title: "Example Quest".into(),
                platform: None,
                icon_url: None,
                cover_url: None,
                game: None,
                schema_synced_at: None,
            };
            let record = GameProgressRecord {
                gaming_account_id: account_id,
                provider_game_id: game.id,
                achievements_total: 2,
                unlocked: 1,
                hardcore_unlocked: 1,
                playtime_minutes: None,
                last_played_at: None,
                completion_award: None,
                synced_at: Some(Utc::now()),
            };
            Ok(vec![(game, record)])
        }

        async fn game_achievements(
            &self,
            _: GamingAccountId,
            _: ProviderGameId,
        ) -> Result<(Vec<AchievementRecord>, Vec<UnlockRecord>), RepositoryError> {
            let (achievement, unlock) = self.records.lock().unwrap().clone().unwrap();
            Ok((vec![achievement], vec![unlock]))
        }
    }

    struct FakeAccounts(Option<GamingAccount>);

    #[async_trait]
    impl GamingAccountRepository for FakeAccounts {
        async fn insert(&self, _: &GamingAccount) -> Result<(), RepositoryError> {
            unimplemented!()
        }
        async fn find_by_id(
            &self,
            _: GamingAccountId,
        ) -> Result<Option<GamingAccount>, RepositoryError> {
            Ok(self.0.clone())
        }
        async fn list_for_user(&self, _: UserId) -> Result<Vec<GamingAccount>, RepositoryError> {
            unimplemented!()
        }
        async fn update(&self, _: &GamingAccount) -> Result<(), RepositoryError> {
            unimplemented!()
        }
        async fn delete(&self, _: GamingAccountId) -> Result<(), RepositoryError> {
            unimplemented!()
        }
        async fn set_credential(
            &self,
            _: GamingAccountId,
            _: Option<&crate::secrets::EncryptedSecret>,
        ) -> Result<(), RepositoryError> {
            unimplemented!()
        }
        async fn credential(
            &self,
            _: GamingAccountId,
        ) -> Result<Option<crate::secrets::EncryptedSecret>, RepositoryError> {
            unimplemented!()
        }
    }

    #[tokio::test]
    async fn stores_valid_snapshots() {
        let progress = Arc::new(FakeProgress::default());
        let service = SnapshotService::new(registry(), progress.clone());

        let stored = service
            .store(&account(), &summary(), &snapshot(), Utc::now())
            .await
            .unwrap();

        assert_eq!(stored.achievements_upserted, 1);
        assert_eq!(stored.unlocks_recorded, 1);
        assert_eq!(*progress.stored.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn rejects_snapshots_that_break_the_contract_without_storing_them() {
        let progress = Arc::new(FakeProgress::default());
        let service = SnapshotService::new(registry(), progress.clone());
        let mut invalid = snapshot();
        invalid.unlocks[0].achievement = ExternalAchievementId::new("unknown").unwrap();

        let error = service
            .store(&account(), &summary(), &invalid, Utc::now())
            .await
            .unwrap_err();

        assert!(matches!(error, SnapshotError::ContractViolations { .. }));
        assert!(
            error
                .to_string()
                .contains("snapshot.unlock_of_unknown_achievement")
        );
        assert_eq!(*progress.stored.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn rejects_mismatched_games_and_unknown_providers() {
        let service = SnapshotService::new(registry(), Arc::new(FakeProgress::default()));
        let mut other_game = summary();
        other_game.game.external_id = ExternalGameId::new("43").unwrap();
        assert!(matches!(
            service
                .store(&account(), &other_game, &snapshot(), Utc::now())
                .await,
            Err(SnapshotError::GameMismatch { .. })
        ));

        let mut stranger = account();
        stranger.provider = ProviderId::new("stranger").unwrap();
        assert_eq!(
            service
                .store(&stranger, &summary(), &snapshot(), Utc::now())
                .await,
            Err(SnapshotError::UnknownProvider(
                ProviderId::new("stranger").unwrap()
            ))
        );
    }

    #[tokio::test]
    async fn library_resolves_fields_with_provider_capabilities() {
        let account = account();
        let queries = ProgressQueries::new(
            registry(),
            Arc::new(FakeAccounts(Some(account.clone()))),
            Arc::new(FakeProgress::default()),
        );

        let library = queries.library(account.id).await.unwrap();

        let progress = &library[0].progress;
        assert_eq!(progress.unlocked, Field::Available(1));
        assert_eq!(progress.hardcore_unlocked, Field::Available(1));
        // The test provider does not declare Playtime.
        assert_eq!(progress.playtime_minutes, Field::Unsupported);
        assert_eq!(progress.completion().value().unwrap().value(), 50.0);
    }

    #[tokio::test]
    async fn achievements_come_back_with_their_unlocks() {
        let account = account();
        let progress = Arc::new(FakeProgress::default());
        let achievement_id = AchievementId::new();
        *progress.records.lock().unwrap() = Some((
            AchievementRecord {
                id: achievement_id,
                provider_game_id: ProviderGameId::new(),
                external_id: ExternalAchievementId::new("first").unwrap(),
                name: Some("First".into()),
                description: None,
                icon_url: None,
                locked_icon_url: None,
                is_secret: None,
                score: None,
                trophy_grade: None,
                category: None,
                global_unlock_rate: None,
                display_order: None,
                removed_at: None,
            },
            UnlockRecord {
                achievement_id,
                variant: UnlockVariant::Hardcore,
                unlocked_at: None,
            },
        ));
        let queries = ProgressQueries::new(
            registry(),
            Arc::new(FakeAccounts(Some(account.clone()))),
            progress,
        );

        let achievements = queries
            .game_achievements(account.id, ProviderGameId::new())
            .await
            .unwrap();

        let entry = &achievements[0];
        assert_eq!(entry.achievement.is_secret, Field::Unsupported);
        assert_eq!(entry.achievement.score, Field::Unavailable);
        assert_eq!(entry.unlocks.len(), 1);
        assert_eq!(entry.unlocks[0].unlocked_at, Field::Unavailable);
    }

    #[tokio::test]
    async fn unknown_accounts_are_reported() {
        let queries = ProgressQueries::new(
            registry(),
            Arc::new(FakeAccounts(None)),
            Arc::new(FakeProgress::default()),
        );
        assert_eq!(
            queries.library(GamingAccountId::new()).await,
            Err(QueryError::AccountNotFound)
        );
    }
}

#[cfg(test)]
mod library_tests {
    use ah_domain::{
        AccountOwnership, EmailAddress, ExternalAccountId, ExternalAchievementId, ExternalGameId,
        Field, UnlockVariant,
    };
    use ah_provider_sdk::model::{ProviderAchievement, ProviderGameRef, ProviderUnlock};
    use ah_provider_sdk::{AuthMethod, Capability, IntegrationStatus, ProviderDescriptor};

    use super::*;
    use crate::testing::{InMemoryAccounts, InMemoryProgress};

    fn steam() -> ProviderId {
        ProviderId::new("steam").unwrap()
    }

    fn queries() -> (
        ProgressQueries,
        Arc<InMemoryAccounts>,
        Arc<InMemoryProgress>,
    ) {
        let descriptor =
            ProviderDescriptor::new(steam(), "Steam", IntegrationStatus::Planned, "Test.")
                .with_auth_methods([AuthMethod::OpenId2])
                .with_capabilities([
                    Capability::Library,
                    Capability::Playtime,
                    Capability::AchievementSchema,
                    Capability::AchievementProgress,
                ]);
        let registry = Arc::new(
            ProviderRegistry::builder()
                .descriptor(descriptor)
                .build()
                .unwrap(),
        );
        let accounts = Arc::new(InMemoryAccounts::default());
        let progress = Arc::new(InMemoryProgress::default());
        (
            ProgressQueries::new(registry, accounts.clone(), progress.clone()),
            accounts,
            progress,
        )
    }

    fn user(name: &str) -> User {
        User::new(
            EmailAddress::new(format!("{name}@example.org")).unwrap(),
            name,
            Utc::now(),
        )
        .unwrap()
    }

    async fn store(
        progress: &InMemoryProgress,
        account: &GamingAccount,
        id: &str,
        minutes: u64,
        achievements: u32,
        unlocked: u32,
    ) {
        let game = ProviderGameSummary {
            game: ProviderGameRef {
                external_id: ExternalGameId::new(id).unwrap(),
            },
            title: format!("Game {id}"),
            platform: Field::Available("PC".into()),
            icon_url: Field::Unavailable,
            cover_url: Field::Unavailable,
            playtime_minutes: Field::Available(minutes),
            last_played_at: Field::Unavailable,
            achievements_total: Field::Unavailable,
            achievements_unlocked: Field::Unavailable,
            completion_award: Field::Unsupported,
        };
        let achievement = |n: u32| ProviderAchievement {
            id: ExternalAchievementId::new(format!("A{n}")).unwrap(),
            name: Field::Available(format!("A{n}")),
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
        let snapshot = GameAchievementsSnapshot {
            game: game.game.clone(),
            achievements: (0..achievements).map(achievement).collect(),
            unlocks: (0..unlocked)
                .map(|n| ProviderUnlock {
                    achievement: ExternalAchievementId::new(format!("A{n}")).unwrap(),
                    variant: UnlockVariant::Standard,
                    unlocked_at: Field::Unavailable,
                })
                .collect(),
            playtime_minutes: Field::Unsupported,
        };
        progress
            .store_game_snapshot(GameSnapshot {
                account_id: account.id,
                provider: &account.provider,
                game: &game,
                achievements: &snapshot,
                synced_at: Utc::now(),
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn summarizes_only_what_was_synchronized() {
        let (queries, accounts, progress) = queries();
        let alice = user("alice");
        let account = GamingAccount::link(
            alice.id,
            steam(),
            ExternalAccountId::new("76561198000000042").unwrap(),
            AccountOwnership::Verified,
            Utc::now(),
        );
        accounts.insert(&account).await.unwrap();
        store(&progress, &account, "10", 600, 4, 4).await;
        store(&progress, &account, "20", 30, 10, 3).await;
        store(&progress, &account, "30", 0, 0, 0).await;

        let summary = queries.summary(&alice, 5).await.unwrap();
        assert_eq!(summary.accounts, 1);
        assert_eq!(summary.games, 3);
        assert_eq!(summary.games_played, 2);
        assert_eq!(summary.games_with_achievements, 2);
        assert_eq!(summary.perfect_games, 1);
        assert_eq!(summary.achievements_total, 14);
        assert_eq!(summary.achievements_unlocked, 7);
        assert_eq!(summary.playtime_minutes, 630);

        let empty = queries.summary(&user("bob"), 5).await.unwrap();
        assert_eq!(
            empty,
            LibrarySummary::default(),
            "nothing linked, nothing invented"
        );
    }

    #[tokio::test]
    async fn games_are_read_only_by_their_owner() {
        let (queries, accounts, progress) = queries();
        let alice = user("alice");
        let account = GamingAccount::link(
            alice.id,
            steam(),
            ExternalAccountId::new("76561198000000042").unwrap(),
            AccountOwnership::Verified,
            Utc::now(),
        );
        accounts.insert(&account).await.unwrap();
        store(&progress, &account, "10", 60, 2, 1).await;

        let games = queries.user_library(&alice).await.unwrap();
        assert_eq!(games.len(), 1);
        let game_id = games[0].entry.game.id;
        let detail = queries
            .user_game(&alice, account.id, game_id)
            .await
            .unwrap();
        assert_eq!(detail.entry.game.title, "Game 10");

        assert_eq!(
            queries
                .user_game(&user("mallory"), account.id, game_id)
                .await
                .unwrap_err(),
            QueryError::AccountNotFound
        );
        assert_eq!(
            queries
                .user_game(&alice, account.id, ProviderGameId::new())
                .await
                .unwrap_err(),
            QueryError::GameNotFound
        );
    }
}

#[cfg(test)]
mod collection_tests {
    use ah_domain::{
        AccountOwnership, CollectionGame, CollectionMapping, EmailAddress, ExternalAccountId,
        ExternalAchievementId, ExternalGameId, Field, MappingStatus, UnlockVariant,
    };
    use ah_provider_sdk::model::{ProviderAchievement, ProviderGameRef, ProviderUnlock};
    use ah_provider_sdk::{AuthMethod, Capability, IntegrationStatus, ProviderDescriptor};

    use super::*;
    use crate::collections::CollectionCatalog;
    use crate::testing::{InMemoryAccounts, InMemoryProgress};

    #[tokio::test]
    async fn collections_are_split_on_the_game_page_only() {
        let steam = ProviderId::new("steam").unwrap();
        let descriptor =
            ProviderDescriptor::new(steam.clone(), "Steam", IntegrationStatus::Planned, "Test.")
                .with_auth_methods([AuthMethod::OpenId2])
                .with_capabilities([
                    Capability::Library,
                    Capability::AchievementSchema,
                    Capability::AchievementProgress,
                ]);
        let registry = Arc::new(
            ProviderRegistry::builder()
                .descriptor(descriptor)
                .build()
                .unwrap(),
        );
        let accounts = Arc::new(InMemoryAccounts::default());
        let progress = Arc::new(InMemoryProgress::default());
        let achievement = |value: &str| ExternalAchievementId::new(value).unwrap();
        let catalog = CollectionCatalog::new(vec![CollectionMapping {
            id: "trilogy".into(),
            version: "1.0.0".into(),
            status: MappingStatus::Draft,
            provider: steam.clone(),
            provider_game_id: ExternalGameId::new("10").unwrap(),
            title: "Trilogy".into(),
            games: vec![
                CollectionGame {
                    key: "one".into(),
                    title: "One".into(),
                    achievements: vec![achievement("A0"), achievement("A1")],
                },
                CollectionGame {
                    key: "two".into(),
                    title: "Two".into(),
                    achievements: vec![achievement("A2")],
                },
            ],
        }])
        .unwrap();
        let queries = ProgressQueries::new(registry, accounts.clone(), progress.clone())
            .with_collections(Arc::new(catalog));

        let user = User::new(EmailAddress::new("p@example.org").unwrap(), "P", Utc::now()).unwrap();
        let account = GamingAccount::link(
            user.id,
            steam.clone(),
            ExternalAccountId::new("76561198000000042").unwrap(),
            AccountOwnership::Verified,
            Utc::now(),
        );
        accounts.insert(&account).await.unwrap();
        let game = ProviderGameSummary {
            game: ProviderGameRef {
                external_id: ExternalGameId::new("10").unwrap(),
            },
            title: "Trilogy".into(),
            platform: Field::Available("PC".into()),
            icon_url: Field::Unavailable,
            cover_url: Field::Unavailable,
            playtime_minutes: Field::Available(60),
            last_played_at: Field::Unavailable,
            achievements_total: Field::Unavailable,
            achievements_unlocked: Field::Unavailable,
            completion_award: Field::Unsupported,
        };
        let definition = |n: u32| ProviderAchievement {
            id: achievement(&format!("A{n}")),
            name: Field::Available(format!("A{n}")),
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
        let unlock = |n: u32| ProviderUnlock {
            achievement: achievement(&format!("A{n}")),
            variant: UnlockVariant::Standard,
            unlocked_at: Field::Unavailable,
        };
        progress
            .store_game_snapshot(GameSnapshot {
                account_id: account.id,
                provider: &steam,
                game: &game,
                achievements: &GameAchievementsSnapshot {
                    game: game.game.clone(),
                    achievements: (0..4).map(definition).collect(),
                    unlocks: vec![unlock(0), unlock(1)],
                    playtime_minutes: Field::Unsupported,
                },
                synced_at: Utc::now(),
            })
            .await
            .unwrap();

        let library = queries.user_library(&user).await.unwrap();
        assert_eq!(
            library.len(),
            1,
            "the list shows the collection as the provider does"
        );
        let detail = queries
            .user_game(&user, account.id, library[0].entry.game.id)
            .await
            .unwrap();
        let parts = &detail.collection.as_ref().unwrap().parts;
        let counts: Vec<_> = parts
            .iter()
            .map(|part| (part.title.as_str(), part.achievements_total, part.unlocked))
            .collect();
        assert_eq!(
            counts,
            vec![
                ("One", 2, 2),
                ("Two", 1, 0),
                ("Trilogy: other achievements", 1, 0)
            ]
        );

        let summary = queries.summary(&user, 5).await.unwrap();
        assert_eq!(summary.games, 1, "a collection counts as one game");
        assert_eq!(summary.perfect_games, 0);
        assert_eq!(summary.achievements_total, 4);
        assert_eq!(summary.achievements_unlocked, 2);
    }
}
