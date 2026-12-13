use std::collections::HashMap;

use ah_application::domain::{
    AchievementId, AchievementRecord, CompletionAward, ExternalAchievementId, ExternalGameId,
    GameId, GameProgressRecord, GamingAccountId, Percentage, ProviderGame, ProviderGameId,
    ProviderId, Score, UnlockRecord,
};
use ah_application::persistence::{
    GameSnapshot, ProgressRepository, RecentUnlockRecord, RepositoryError, StoredSnapshot,
};
use async_trait::async_trait;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error, to_u32};

/// [`ProgressRepository`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgProgressRepository {
    pool: PgPool,
}

impl PgProgressRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn affected(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[async_trait]
impl ProgressRepository for PgProgressRepository {
    async fn store_game_snapshot(
        &self,
        snapshot: GameSnapshot<'_>,
    ) -> Result<StoredSnapshot, RepositoryError> {
        let summary = snapshot.game;
        let achievements = &snapshot.achievements.achievements;
        let mut tx = self.pool.begin().await.map_err(map_error)?;

        // 1. The provider game, shared by every account that owns it.
        let provider_game_id: Uuid = sqlx::query_scalar(
            "INSERT INTO provider_games
                 (id, provider_id, external_game_id, title, platform, icon_url, cover_url,
                  schema_synced_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (provider_id, external_game_id) DO UPDATE SET
                 title = EXCLUDED.title,
                 platform = EXCLUDED.platform,
                 icon_url = EXCLUDED.icon_url,
                 cover_url = EXCLUDED.cover_url,
                 schema_synced_at = EXCLUDED.schema_synced_at,
                 updated_at = now()
             RETURNING id",
        )
        .bind(Uuid::now_v7())
        .bind(snapshot.provider.as_str())
        .bind(summary.game.external_id.as_str())
        .bind(&summary.title)
        .bind(summary.platform.value().map(String::as_str))
        .bind(summary.icon_url.value().map(|url| url.as_str()))
        .bind(summary.cover_url.value().map(|url| url.as_str()))
        .bind(snapshot.synced_at)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;

        // 2. Achievement definitions. An achievement that comes back is no longer "removed".
        let mut ids = HashMap::with_capacity(achievements.len());
        for achievement in achievements {
            let score = achievement.score.value();
            let score_value = score
                .map(|score| i64::try_from(score.value()))
                .transpose()
                .map_err(|_| RepositoryError::Invalid("score value is too large".to_owned()))?;
            let display_order = achievement
                .display_order
                .value()
                .map(|order| i32::try_from(*order))
                .transpose()
                .map_err(|_| RepositoryError::Invalid("display order is too large".to_owned()))?;
            let metadata = if achievement.metadata.is_null() {
                serde_json::json!({})
            } else {
                achievement.metadata.clone()
            };

            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO achievements
                     (id, provider_game_id, external_achievement_id, name, description, icon_url,
                      locked_icon_url, is_secret, score_kind, score_value, trophy_grade, category,
                      global_unlock_rate, display_order, provider_metadata)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                 ON CONFLICT (provider_game_id, external_achievement_id) DO UPDATE SET
                     name = EXCLUDED.name,
                     description = EXCLUDED.description,
                     icon_url = EXCLUDED.icon_url,
                     locked_icon_url = EXCLUDED.locked_icon_url,
                     is_secret = EXCLUDED.is_secret,
                     score_kind = EXCLUDED.score_kind,
                     score_value = EXCLUDED.score_value,
                     trophy_grade = EXCLUDED.trophy_grade,
                     category = EXCLUDED.category,
                     global_unlock_rate = EXCLUDED.global_unlock_rate,
                     display_order = EXCLUDED.display_order,
                     provider_metadata = EXCLUDED.provider_metadata,
                     removed_at = NULL,
                     updated_at = now()
                 RETURNING id",
            )
            .bind(Uuid::now_v7())
            .bind(provider_game_id)
            .bind(achievement.id.as_str())
            .bind(achievement.name.value().map(String::as_str))
            .bind(achievement.description.value().map(String::as_str))
            .bind(achievement.icon_url.value().map(|url| url.as_str()))
            .bind(achievement.locked_icon_url.value().map(|url| url.as_str()))
            .bind(achievement.is_secret.value().copied())
            .bind(score.map(|score| score.kind().to_string()))
            .bind(score_value)
            .bind(achievement.trophy_grade.value().map(|grade| grade.as_str()))
            .bind(
                achievement
                    .category
                    .value()
                    .map(|category| category.as_str()),
            )
            .bind(
                achievement
                    .global_unlock_rate
                    .value()
                    .map(|rate| rate.value()),
            )
            .bind(display_order)
            .bind(&metadata)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_error)?;
            ids.insert(achievement.id.as_str(), id);
        }

        // 3. Achievements the provider no longer lists: flagged, never deleted.
        let listed: Vec<String> = achievements
            .iter()
            .map(|achievement| achievement.id.as_str().to_owned())
            .collect();
        let removed = sqlx::query(
            "UPDATE achievements SET removed_at = $3, updated_at = now()
             WHERE provider_game_id = $1 AND removed_at IS NULL
               AND NOT (external_achievement_id = ANY($2))",
        )
        .bind(provider_game_id)
        .bind(&listed)
        .bind(snapshot.synced_at)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?
        .rows_affected();

        // 4. The account's unlocks for this game.
        let account_id = snapshot.account_id.as_uuid();
        let mut unlock_keys = Vec::with_capacity(snapshot.achievements.unlocks.len());
        for unlock in &snapshot.achievements.unlocks {
            let achievement_id = *ids.get(unlock.achievement.as_str()).ok_or_else(|| {
                RepositoryError::Invalid(format!(
                    "unlock of unknown achievement {}",
                    unlock.achievement
                ))
            })?;
            sqlx::query(
                "INSERT INTO user_achievements (gaming_account_id, achievement_id, variant,
                                                unlocked_at)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (gaming_account_id, achievement_id, variant)
                 DO UPDATE SET unlocked_at = EXCLUDED.unlocked_at",
            )
            .bind(account_id)
            .bind(achievement_id)
            .bind(unlock.variant.as_str())
            .bind(unlock.unlocked_at.value().copied())
            .execute(&mut *tx)
            .await
            .map_err(map_error)?;
            unlock_keys.push(format!("{achievement_id}:{}", unlock.variant.as_str()));
        }

        // Unlocks that disappeared (for example after a provider reset). Unlocks of removed
        // achievements are kept as history.
        let revoked = sqlx::query(
            "DELETE FROM user_achievements ua
             USING achievements a
             WHERE ua.achievement_id = a.id
               AND a.provider_game_id = $2
               AND a.removed_at IS NULL
               AND ua.gaming_account_id = $1
               AND NOT ((ua.achievement_id::text || ':' || ua.variant) = ANY($3))",
        )
        .bind(account_id)
        .bind(provider_game_id)
        .bind(&unlock_keys)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?
        .rows_affected();

        // 5. Progress of the account on this game.
        let playtime = summary
            .playtime_minutes
            .value()
            .map(|minutes| i64::try_from(*minutes))
            .transpose()
            .map_err(|_| RepositoryError::Invalid("playtime is too large".to_owned()))?;
        let award = summary.completion_award.value();
        // A playtime or last play time the provider stops reporting (RetroAchievements only
        // reports the last play time of recent games) is kept, not erased. Awards are replaced:
        // a provider can take one back when a game gains achievements.
        sqlx::query(
            "INSERT INTO game_progress (gaming_account_id, provider_game_id, playtime_minutes,
                                        last_played_at, completion_award, completion_award_at,
                                        synced_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (gaming_account_id, provider_game_id) DO UPDATE SET
                 playtime_minutes = COALESCE(EXCLUDED.playtime_minutes,
                                             game_progress.playtime_minutes),
                 last_played_at = COALESCE(EXCLUDED.last_played_at, game_progress.last_played_at),
                 completion_award = EXCLUDED.completion_award,
                 completion_award_at = EXCLUDED.completion_award_at,
                 synced_at = EXCLUDED.synced_at,
                 updated_at = now()",
        )
        .bind(account_id)
        .bind(provider_game_id)
        .bind(playtime)
        .bind(summary.last_played_at.value().copied())
        .bind(award.map(|award| award.kind.as_str()))
        .bind(award.and_then(|award| award.awarded_at))
        .bind(snapshot.synced_at)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;

        tx.commit().await.map_err(map_error)?;

        Ok(StoredSnapshot {
            provider_game_id: ProviderGameId::from_uuid(provider_game_id),
            achievements_upserted: count(achievements.len()),
            achievements_removed: affected(removed),
            unlocks_recorded: count(unlock_keys.len()),
            unlocks_revoked: affected(revoked),
        })
    }

    async fn recent_unlocks(
        &self,
        accounts: &[GamingAccountId],
        limit: u32,
    ) -> Result<Vec<RecentUnlockRecord>, RepositoryError> {
        let ids: Vec<Uuid> = accounts.iter().map(GamingAccountId::as_uuid).collect();
        // A hardcore unlock is also recorded as a standard one, so each unlock is listed once.
        let rows = sqlx::query(
            "SELECT ua.gaming_account_id, a.provider_game_id, pg.title, a.name, a.icon_url,
                    ua.unlocked_at
             FROM user_achievements ua
             JOIN achievements a ON a.id = ua.achievement_id
             JOIN provider_games pg ON pg.id = a.provider_game_id
             WHERE ua.gaming_account_id = ANY($1)
               AND ua.variant = 'standard'
               AND ua.unlocked_at IS NOT NULL
               AND a.removed_at IS NULL
             ORDER BY ua.unlocked_at DESC, a.id
             LIMIT $2",
        )
        .bind(ids)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter()
            .map(|row| {
                Ok(RecentUnlockRecord {
                    account_id: GamingAccountId::from_uuid(
                        row.try_get::<Uuid, _>("gaming_account_id")
                            .map_err(map_error)?,
                    ),
                    provider_game_id: ProviderGameId::from_uuid(
                        row.try_get::<Uuid, _>("provider_game_id")
                            .map_err(map_error)?,
                    ),
                    game_title: row.try_get("title").map_err(map_error)?,
                    achievement_name: row.try_get("name").map_err(map_error)?,
                    icon_url: row.try_get("icon_url").map_err(map_error)?,
                    unlocked_at: row.try_get("unlocked_at").map_err(map_error)?,
                })
            })
            .collect()
    }

    async fn library(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Vec<(ProviderGame, GameProgressRecord)>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT pg.id, pg.provider_id, pg.external_game_id, pg.title, pg.platform,
                    pg.icon_url, pg.cover_url, pg.game_id, pg.game_link_source,
                    pg.schema_synced_at,
                    gp.playtime_minutes, gp.last_played_at, gp.synced_at,
                    gp.completion_award, gp.completion_award_at,
                    (SELECT count(*) FROM achievements a
                      WHERE a.provider_game_id = pg.id AND a.removed_at IS NULL)
                        AS achievements_total,
                    (SELECT count(*) FROM user_achievements ua
                       JOIN achievements a ON a.id = ua.achievement_id
                      WHERE ua.gaming_account_id = gp.gaming_account_id
                        AND a.provider_game_id = pg.id AND a.removed_at IS NULL
                        AND ua.variant = 'standard') AS unlocked,
                    (SELECT count(*) FROM user_achievements ua
                       JOIN achievements a ON a.id = ua.achievement_id
                      WHERE ua.gaming_account_id = gp.gaming_account_id
                        AND a.provider_game_id = pg.id AND a.removed_at IS NULL
                        AND ua.variant = 'hardcore') AS hardcore_unlocked
             FROM game_progress gp
             JOIN provider_games pg ON pg.id = gp.provider_game_id
             WHERE gp.gaming_account_id = $1
             ORDER BY gp.last_played_at DESC NULLS LAST, pg.title, pg.id",
        )
        .bind(account_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;

        rows.iter()
            .map(|row| {
                let game = provider_game_from_row(row)?;
                let playtime: Option<i64> = row.try_get("playtime_minutes").map_err(map_error)?;
                let record = GameProgressRecord {
                    gaming_account_id: account_id,
                    provider_game_id: game.id,
                    achievements_total: to_u32(
                        "achievements_total",
                        row.try_get("achievements_total").map_err(map_error)?,
                    )?,
                    unlocked: to_u32("unlocked", row.try_get("unlocked").map_err(map_error)?)?,
                    hardcore_unlocked: to_u32(
                        "hardcore_unlocked",
                        row.try_get("hardcore_unlocked").map_err(map_error)?,
                    )?,
                    playtime_minutes: playtime
                        .map(|minutes| {
                            u64::try_from(minutes)
                                .map_err(|error| corrupt("playtime_minutes", error))
                        })
                        .transpose()?,
                    last_played_at: row.try_get("last_played_at").map_err(map_error)?,
                    completion_award: completion_award(row)?,
                    synced_at: row.try_get("synced_at").map_err(map_error)?,
                };
                Ok((game, record))
            })
            .collect()
    }

    async fn game_achievements(
        &self,
        account_id: GamingAccountId,
        provider_game_id: ProviderGameId,
    ) -> Result<(Vec<AchievementRecord>, Vec<UnlockRecord>), RepositoryError> {
        let achievement_rows = sqlx::query(
            "SELECT id, provider_game_id, external_achievement_id, name, description, icon_url,
                    locked_icon_url, is_secret, score_kind, score_value, trophy_grade, category,
                    global_unlock_rate, display_order, removed_at
             FROM achievements
             WHERE provider_game_id = $1
             ORDER BY display_order NULLS LAST, external_achievement_id",
        )
        .bind(provider_game_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;

        let unlock_rows = sqlx::query(
            "SELECT ua.achievement_id, ua.variant, ua.unlocked_at
             FROM user_achievements ua
             JOIN achievements a ON a.id = ua.achievement_id
             WHERE ua.gaming_account_id = $1 AND a.provider_game_id = $2
             ORDER BY ua.unlocked_at NULLS LAST, ua.achievement_id, ua.variant",
        )
        .bind(account_id.as_uuid())
        .bind(provider_game_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;

        let achievements = achievement_rows
            .iter()
            .map(achievement_from_row)
            .collect::<Result<Vec<_>, _>>()?;
        let unlocks = unlock_rows
            .iter()
            .map(|row| {
                let variant: String = row.try_get("variant").map_err(map_error)?;
                Ok(UnlockRecord {
                    achievement_id: AchievementId::from_uuid(
                        row.try_get("achievement_id").map_err(map_error)?,
                    ),
                    variant: variant.parse().map_err(|error| corrupt("variant", error))?,
                    unlocked_at: row.try_get("unlocked_at").map_err(map_error)?,
                })
            })
            .collect::<Result<Vec<_>, RepositoryError>>()?;
        Ok((achievements, unlocks))
    }
}

fn completion_award(row: &PgRow) -> Result<Option<CompletionAward>, RepositoryError> {
    let kind: Option<String> = row.try_get("completion_award").map_err(map_error)?;
    kind.map(|kind| {
        Ok(CompletionAward {
            kind: kind
                .parse()
                .map_err(|error| corrupt("completion_award", error))?,
            awarded_at: row.try_get("completion_award_at").map_err(map_error)?,
        })
    })
    .transpose()
}

fn provider_game_from_row(row: &PgRow) -> Result<ProviderGame, RepositoryError> {
    let game_id: Option<Uuid> = row.try_get("game_id").map_err(map_error)?;
    let link_source: Option<String> = row.try_get("game_link_source").map_err(map_error)?;
    let game = match (game_id, link_source) {
        (Some(id), Some(source)) => Some((
            GameId::from_uuid(id),
            source
                .parse()
                .map_err(|error| corrupt("game_link_source", error))?,
        )),
        _ => None,
    };
    Ok(ProviderGame {
        id: ProviderGameId::from_uuid(row.try_get("id").map_err(map_error)?),
        provider: ProviderId::new(row.try_get::<String, _>("provider_id").map_err(map_error)?)
            .map_err(|error| corrupt("provider_id", error))?,
        external_id: ExternalGameId::new(
            row.try_get::<String, _>("external_game_id")
                .map_err(map_error)?,
        )
        .map_err(|error| corrupt("external_game_id", error))?,
        title: row.try_get("title").map_err(map_error)?,
        platform: row.try_get("platform").map_err(map_error)?,
        icon_url: row.try_get("icon_url").map_err(map_error)?,
        cover_url: row.try_get("cover_url").map_err(map_error)?,
        game,
        schema_synced_at: row.try_get("schema_synced_at").map_err(map_error)?,
    })
}

fn achievement_from_row(row: &PgRow) -> Result<AchievementRecord, RepositoryError> {
    let score_kind: Option<String> = row.try_get("score_kind").map_err(map_error)?;
    let score_value: Option<i64> = row.try_get("score_value").map_err(map_error)?;
    let score = match (score_kind, score_value) {
        (Some(kind), Some(value)) => Some(Score::new(
            kind.parse().map_err(|error| corrupt("score_kind", error))?,
            u64::try_from(value).map_err(|error| corrupt("score_value", error))?,
        )),
        _ => None,
    };
    let optional_text = |column: &str| -> Result<Option<String>, RepositoryError> {
        row.try_get(column).map_err(map_error)
    };
    let display_order: Option<i32> = row.try_get("display_order").map_err(map_error)?;
    let rate: Option<f64> = row.try_get("global_unlock_rate").map_err(map_error)?;

    Ok(AchievementRecord {
        id: AchievementId::from_uuid(row.try_get("id").map_err(map_error)?),
        provider_game_id: ProviderGameId::from_uuid(
            row.try_get("provider_game_id").map_err(map_error)?,
        ),
        external_id: ExternalAchievementId::new(
            row.try_get::<String, _>("external_achievement_id")
                .map_err(map_error)?,
        )
        .map_err(|error| corrupt("external_achievement_id", error))?,
        name: optional_text("name")?,
        description: optional_text("description")?,
        icon_url: optional_text("icon_url")?,
        locked_icon_url: optional_text("locked_icon_url")?,
        is_secret: row.try_get("is_secret").map_err(map_error)?,
        score,
        trophy_grade: optional_text("trophy_grade")?
            .map(|grade| {
                grade
                    .parse()
                    .map_err(|error| corrupt("trophy_grade", error))
            })
            .transpose()?,
        category: optional_text("category")?
            .map(|category| category.parse().map_err(|error| corrupt("category", error)))
            .transpose()?,
        global_unlock_rate: rate
            .map(|rate| Percentage::new(rate).map_err(|error| corrupt("global_unlock_rate", error)))
            .transpose()?,
        display_order: display_order
            .map(|order| u32::try_from(order).map_err(|error| corrupt("display_order", error)))
            .transpose()?,
        removed_at: row.try_get("removed_at").map_err(map_error)?,
    })
}
