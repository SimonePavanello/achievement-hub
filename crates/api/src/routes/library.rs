//! The signed-in user's synchronized games and achievements.
//!
//! * `GET /api/v1/me/summary`: totals and the latest unlocks, for the overview.
//! * `GET /api/v1/me/games`: every game of the user's accounts, with progress.
//! * `GET /api/v1/me/accounts/{account_id}/games/{game_id}`: one game with its achievements.
//!
//! Optional values are `Field` objects: `{"status": "available", "value": …}`, or
//! `{"status": "unavailable" | "unsupported" | "not_synced"}`. Nothing is estimated: a value the
//! provider did not give stays unavailable. Scores of different providers are never added up.

use ah_application::domain::{Field, GamingAccountId, ProviderGameId, UnlockVariant};
use ah_application::persistence::RecentUnlockRecord;
use ah_application::progress::{AchievementWithUnlocks, UserGame};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::extract::CurrentUser;
use crate::problem::ApiError;

/// Percentage of `unlocked` over `total`, with one decimal. Unavailable for games without
/// achievements; otherwise the state of the counts (for example `not_synced`).
fn completion(total: &Field<u32>, unlocked: &Field<u32>) -> Field<f64> {
    match (total, unlocked) {
        (Field::Available(total), Field::Available(unlocked)) if *total > 0 => {
            let ratio = f64::from((*unlocked).min(*total)) / f64::from(*total);
            Field::Available((ratio * 1000.0).round() / 10.0)
        }
        (Field::Available(_), _) => Field::Unavailable,
        (other, _) => other.clone().map(|_| 0.0),
    }
}

/// A game of one of the user's accounts.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct GameDto {
    pub account_id: String,
    pub provider_game_id: String,
    /// Provider ID, for example `steam`.
    pub provider: String,
    pub title: String,
    pub platform: Option<String>,
    /// Small icon from the provider, when it has one.
    pub icon_url: Option<String>,
    pub cover_url: Option<String>,
    #[schema(value_type = Object)]
    pub playtime_minutes: Field<u64>,
    #[schema(value_type = Object)]
    pub last_played_at: Field<DateTime<Utc>>,
    #[schema(value_type = Object)]
    pub achievements_total: Field<u32>,
    #[schema(value_type = Object)]
    pub achievements_unlocked: Field<u32>,
    /// Unlocked achievements over the total, in percent with one decimal.
    #[schema(value_type = Object)]
    pub completion_percent: Field<f64>,
    /// When the game's achievements were last synchronized.
    pub synced_at: Option<DateTime<Utc>>,
}

impl From<&UserGame> for GameDto {
    fn from(game: &UserGame) -> Self {
        let progress = &game.entry.progress;
        let provider_game = &game.entry.game;
        Self {
            account_id: game.account.id.to_string(),
            provider_game_id: provider_game.id.to_string(),
            provider: provider_game.provider.to_string(),
            title: provider_game.title.clone(),
            platform: provider_game.platform.clone(),
            icon_url: provider_game.icon_url.clone(),
            cover_url: provider_game.cover_url.clone(),
            playtime_minutes: progress.playtime_minutes.clone(),
            last_played_at: progress.last_played_at.clone(),
            achievements_total: progress.achievements_total.clone(),
            achievements_unlocked: progress.unlocked.clone(),
            completion_percent: completion(&progress.achievements_total, &progress.unlocked),
            synced_at: progress.synced_at,
        }
    }
}

/// The user's games.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct GameListResponse {
    pub games: Vec<GameDto>,
}

/// How to order the games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GameSort {
    /// Most recently played first (default).
    #[default]
    Recent,
    Title,
    /// Highest completion first; games without achievements last.
    Completion,
    /// Most played first.
    Playtime,
}

/// Ordering and filters of the game list.
#[derive(Debug, Clone, Deserialize, IntoParams)]
pub struct GameListQuery {
    /// `recent` (default), `title`, `completion` or `playtime`.
    pub sort: Option<GameSort>,
    /// Only games of this provider, for example `steam`.
    pub provider: Option<String>,
}

/// An achievement and whether the account unlocked it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct AchievementDto {
    pub id: String,
    #[schema(value_type = Object)]
    pub name: Field<String>,
    /// `unavailable` when the provider withholds it (Steam does for hidden achievements).
    #[schema(value_type = Object)]
    pub description: Field<String>,
    #[schema(value_type = Object)]
    pub icon_url: Field<String>,
    #[schema(value_type = Object)]
    pub locked_icon_url: Field<String>,
    #[schema(value_type = Object)]
    pub hidden: Field<bool>,
    /// Share of the provider's players who unlocked it, in percent.
    #[schema(value_type = Object)]
    pub global_unlock_rate: Field<f64>,
    #[schema(value_type = Object)]
    pub display_order: Field<u32>,
    /// The provider no longer lists it; kept as history.
    pub removed: bool,
    pub unlocked: bool,
    /// When it was unlocked: only for unlocked achievements, `unavailable` when the time is
    /// unknown.
    #[schema(value_type = Object)]
    pub unlocked_at: Option<Field<DateTime<Utc>>>,
}

impl From<&AchievementWithUnlocks> for AchievementDto {
    fn from(item: &AchievementWithUnlocks) -> Self {
        let achievement = &item.achievement;
        let unlock = item
            .unlocks
            .iter()
            .find(|unlock| unlock.variant == UnlockVariant::Standard);
        Self {
            id: achievement.id.to_string(),
            name: achievement.name.clone(),
            description: achievement.description.clone(),
            icon_url: achievement.icon_url.clone(),
            locked_icon_url: achievement.locked_icon_url.clone(),
            hidden: achievement.is_secret.clone(),
            global_unlock_rate: achievement
                .global_unlock_rate
                .clone()
                .map(|rate| rate.value()),
            display_order: achievement.display_order.clone(),
            removed: achievement.removed,
            unlocked: unlock.is_some(),
            unlocked_at: unlock.map(|unlock| unlock.unlocked_at.clone()),
        }
    }
}

/// A game with its achievements, in the provider's display order.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct GameDetailResponse {
    pub game: GameDto,
    pub achievements: Vec<AchievementDto>,
}

/// A recent unlock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RecentUnlockDto {
    pub account_id: String,
    pub provider_game_id: String,
    pub game_title: String,
    pub achievement_name: Option<String>,
    pub icon_url: Option<String>,
    pub unlocked_at: DateTime<Utc>,
}

impl From<&RecentUnlockRecord> for RecentUnlockDto {
    fn from(unlock: &RecentUnlockRecord) -> Self {
        Self {
            account_id: unlock.account_id.to_string(),
            provider_game_id: unlock.provider_game_id.to_string(),
            game_title: unlock.game_title.clone(),
            achievement_name: unlock.achievement_name.clone(),
            icon_url: unlock.icon_url.clone(),
            unlocked_at: unlock.unlocked_at,
        }
    }
}

/// Totals over the user's synchronized games.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SummaryResponse {
    /// Linked gaming accounts.
    pub accounts: u32,
    pub games: u32,
    /// Games with recorded playtime.
    pub games_played: u32,
    pub games_with_achievements: u32,
    /// Games with every achievement unlocked.
    pub perfect_games: u32,
    pub achievements_total: u32,
    pub achievements_unlocked: u32,
    /// Unlocked over total achievements, in percent; `null` without achievements.
    pub completion_percent: Option<f64>,
    pub playtime_minutes: u64,
    /// Newest first; unlocks at an unknown time are not listed.
    pub recent_unlocks: Vec<RecentUnlockDto>,
}

fn not_found() -> ApiError {
    ApiError::not_found("No game with this ID exists among your accounts.")
}

/// Totals and the latest unlocks of the signed-in user.
#[utoipa::path(
    get,
    path = "/api/v1/me/summary",
    tag = "me",
    security(("session" = [])),
    responses(
        (status = 200, description = "Totals over the synchronized games", body = SummaryResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn summary(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
) -> Result<Json<SummaryResponse>, ApiError> {
    let summary = state.progress.summary(&auth.user, 10).await?;
    let completion_percent = (summary.achievements_total > 0).then(|| {
        let ratio =
            f64::from(summary.achievements_unlocked) / f64::from(summary.achievements_total);
        (ratio * 1000.0).round() / 10.0
    });
    Ok(Json(SummaryResponse {
        accounts: summary.accounts,
        games: summary.games,
        games_played: summary.games_played,
        games_with_achievements: summary.games_with_achievements,
        perfect_games: summary.perfect_games,
        achievements_total: summary.achievements_total,
        achievements_unlocked: summary.achievements_unlocked,
        completion_percent,
        playtime_minutes: summary.playtime_minutes,
        recent_unlocks: summary.recent_unlocks.iter().map(Into::into).collect(),
    }))
}

fn sort_games(games: &mut [GameDto], sort: GameSort) {
    let title = |game: &GameDto| game.title.to_lowercase();
    match sort {
        GameSort::Recent => games.sort_by(|a, b| {
            b.last_played_at
                .value()
                .cmp(&a.last_played_at.value())
                .then_with(|| title(a).cmp(&title(b)))
        }),
        GameSort::Title => games.sort_by_key(title),
        GameSort::Completion => games.sort_by(|a, b| {
            let key = |game: &GameDto| game.completion_percent.value().copied().unwrap_or(-1.0);
            key(b)
                .total_cmp(&key(a))
                .then_with(|| {
                    b.achievements_unlocked
                        .value()
                        .cmp(&a.achievements_unlocked.value())
                })
                .then_with(|| title(a).cmp(&title(b)))
        }),
        GameSort::Playtime => games.sort_by(|a, b| {
            b.playtime_minutes
                .value()
                .cmp(&a.playtime_minutes.value())
                .then_with(|| title(a).cmp(&title(b)))
        }),
    }
}

/// Every game of the signed-in user's accounts.
#[utoipa::path(
    get,
    path = "/api/v1/me/games",
    tag = "me",
    security(("session" = [])),
    params(GameListQuery),
    responses(
        (status = 200, description = "The user's games", body = GameListResponse),
        (status = 400, description = "Invalid query", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn list_games(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    query: Result<Query<GameListQuery>, QueryRejection>,
) -> Result<Json<GameListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| {
        ApiError::malformed_request(
            "`sort` must be recent, title, completion or playtime; `provider` a provider ID.",
        )
    })?;
    let mut games: Vec<GameDto> = state
        .progress
        .user_library(&auth.user)
        .await?
        .iter()
        .filter(|game| {
            query
                .provider
                .as_deref()
                .is_none_or(|provider| game.entry.game.provider.as_str() == provider)
        })
        .map(Into::into)
        .collect();
    sort_games(&mut games, query.sort.unwrap_or_default());
    Ok(Json(GameListResponse { games }))
}

/// One game of one of the signed-in user's accounts, with its achievements.
#[utoipa::path(
    get,
    path = "/api/v1/me/accounts/{account_id}/games/{game_id}",
    tag = "me",
    security(("session" = [])),
    params(
        ("account_id" = String, Path, description = "Gaming account ID"),
        ("game_id" = String, Path, description = "Provider game ID")
    ),
    responses(
        (status = 200, description = "The game and its achievements", body = GameDetailResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "No such game among the user's accounts",
            body = crate::problem::Problem, content_type = "application/problem+json")
    )
)]
pub async fn game_detail(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Path((account_id, game_id)): Path<(String, String)>,
) -> Result<Json<GameDetailResponse>, ApiError> {
    let account_id = Uuid::parse_str(&account_id)
        .map(GamingAccountId::from_uuid)
        .map_err(|_| not_found())?;
    let game_id = Uuid::parse_str(&game_id)
        .map(ProviderGameId::from_uuid)
        .map_err(|_| not_found())?;
    let detail = state
        .progress
        .user_game(&auth.user, account_id, game_id)
        .await?;
    let game = UserGame {
        account: detail.account,
        entry: detail.entry,
    };
    let mut achievements: Vec<AchievementDto> =
        detail.achievements.iter().map(Into::into).collect();
    achievements.sort_by_key(|achievement| {
        (
            achievement.removed,
            achievement
                .display_order
                .value()
                .copied()
                .unwrap_or(u32::MAX),
        )
    });
    Ok(Json(GameDetailResponse {
        game: (&game).into(),
        achievements,
    }))
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/me/summary", get(summary))
        .route("/api/v1/me/games", get(list_games))
        .route(
            "/api/v1/me/accounts/{account_id}/games/{game_id}",
            get(game_detail),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_never_invents_a_percentage() {
        assert_eq!(
            completion(&Field::Available(8), &Field::Available(3)),
            Field::Available(37.5)
        );
        assert_eq!(
            completion(&Field::Available(3), &Field::Available(1)),
            Field::Available(33.3)
        );
        assert_eq!(
            completion(&Field::Available(0), &Field::Available(0)),
            Field::Unavailable,
            "no achievements, no percentage"
        );
        assert_eq!(
            completion(&Field::NotSynced, &Field::NotSynced),
            Field::NotSynced
        );
    }
}
