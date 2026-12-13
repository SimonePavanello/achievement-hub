//! Steam responses to provider DTOs. Nothing is invented: a value Steam does not give is
//! `Unavailable`, and data Steam never has (points, trophy grades) is `Unsupported`.

use std::collections::{HashMap, HashSet};

use ah_domain::{Field, Percentage, UnlockVariant};
use ah_provider_sdk::ProviderError;
use ah_provider_sdk::model::{
    ExternalAccountId, ExternalAchievementId, ExternalGameId, GameAchievementsSnapshot,
    ProviderAchievement, ProviderGameRef, ProviderGameSummary, ProviderProfile, ProviderUnlock,
};
use chrono::{DateTime, Utc};
use url::Url;

use crate::dto::{OwnedGame, PlayerAchievement, PlayerSummary, SchemaAchievement};

/// Community icon of an owned game. The pattern is documented with `GetOwnedGames`.
const APP_ICON_BASE: &str = "https://media.steampowered.com/steamcommunity/public/images/apps";

fn invalid(reason: impl Into<String>) -> ProviderError {
    ProviderError::InvalidResponse {
        reason: reason.into(),
    }
}

/// An `https` URL, or `Unavailable`. Other schemes are not shown to users.
fn https_url(value: Option<&str>) -> Field<Url> {
    value
        .filter(|value| !value.is_empty())
        .and_then(|value| Url::parse(value).ok())
        .filter(|url| url.scheme() == "https")
        .map_or(Field::Unavailable, Field::Available)
}

fn text(value: Option<&str>) -> Field<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or(Field::Unavailable, |value| {
            Field::Available(value.to_owned())
        })
}

/// Unix seconds; Steam uses `0` for "unknown", which is never 1970-01-01.
fn timestamp(seconds: i64) -> Field<DateTime<Utc>> {
    if seconds <= 0 {
        return Field::Unavailable;
    }
    DateTime::from_timestamp(seconds, 0).map_or(Field::Unavailable, Field::Available)
}

pub(crate) fn account_id(steam_id: &str) -> Result<ExternalAccountId, ProviderError> {
    ExternalAccountId::new(steam_id).map_err(|_| invalid("Steam returned an invalid SteamID"))
}

pub(crate) fn profile(summary: PlayerSummary) -> Result<ProviderProfile, ProviderError> {
    let display_name = summary
        .personaname
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(summary.steamid.as_str())
        .to_owned();
    Ok(ProviderProfile {
        external_id: account_id(&summary.steamid)?,
        display_name,
        avatar_url: https_url(summary.avatarfull.as_deref()),
        profile_url: https_url(summary.profileurl.as_deref()),
        score_totals: Vec::new(),
    })
}

fn app_icon(app_id: u32, hash: Option<&str>) -> Field<Url> {
    let Some(hash) = hash.filter(|hash| !hash.is_empty()) else {
        return Field::Unavailable;
    };
    if !hash.chars().all(|char| char.is_ascii_hexdigit()) {
        return Field::Unavailable;
    }
    https_url(Some(&format!("{APP_ICON_BASE}/{app_id}/{hash}.jpg")))
}

pub(crate) fn game_ref(app_id: u32) -> Result<ProviderGameRef, ProviderError> {
    Ok(ProviderGameRef {
        external_id: ExternalGameId::new(app_id.to_string())
            .map_err(|_| invalid("Steam returned an invalid app ID"))?,
    })
}

pub(crate) fn library(games: Vec<OwnedGame>) -> Result<Vec<ProviderGameSummary>, ProviderError> {
    games
        .into_iter()
        .map(|game| {
            let title = game
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("Steam app {}", game.appid), str::to_owned);
            Ok(ProviderGameSummary {
                game: game_ref(game.appid)?,
                title,
                platform: Field::Available("PC".to_owned()),
                icon_url: app_icon(game.appid, game.img_icon_url.as_deref()),
                // Store artwork URLs are not part of the documented Web API.
                cover_url: Field::Unavailable,
                playtime_minutes: Field::Available(game.playtime_forever),
                last_played_at: timestamp(game.rtime_last_played),
                // GetOwnedGames does not report achievement counts.
                achievements_total: Field::Unavailable,
                achievements_unlocked: Field::Unavailable,
                completion_award: Field::Unsupported,
            })
        })
        .collect()
}

fn achievement_id(api_name: &str) -> Result<ExternalAchievementId, ProviderError> {
    ExternalAchievementId::new(api_name)
        .map_err(|_| invalid("Steam returned an invalid achievement name"))
}

fn rarity(rates: &HashMap<String, f64>, api_name: &str) -> Field<Percentage> {
    rates
        .get(api_name)
        .and_then(|rate| Percentage::new(*rate).ok())
        .map_or(Field::Unavailable, Field::Available)
}

fn definition(
    schema: &SchemaAchievement,
    player: Option<&PlayerAchievement>,
    order: u32,
    rates: &HashMap<String, f64>,
) -> Result<ProviderAchievement, ProviderError> {
    // The schema is the reference; the player's list (same language) fills gaps, such as the
    // description of a hidden achievement once it is unlocked.
    let name = text(schema.display_name.as_deref())
        .or_else(|| text(player.and_then(|player| player.name.as_deref())));
    let description = text(schema.description.as_deref())
        .or_else(|| text(player.and_then(|player| player.description.as_deref())));
    Ok(ProviderAchievement {
        id: achievement_id(&schema.name)?,
        name,
        description,
        icon_url: https_url(schema.icon.as_deref()),
        locked_icon_url: https_url(schema.icongray.as_deref()),
        is_secret: Field::Available(schema.hidden.is_some_and(|hidden| hidden.is_set())),
        score: Field::Unsupported,
        trophy_grade: Field::Unsupported,
        category: Field::Unavailable,
        global_unlock_rate: rarity(rates, &schema.name),
        display_order: Field::Available(order),
        metadata: serde_json::Value::Object(serde_json::Map::new()),
    })
}

/// An achievement the player has but the schema lacks (schema out of date): defined from the
/// player's list, which carries the name and description in the same language.
fn definition_from_player(
    player: &PlayerAchievement,
    order: u32,
    rates: &HashMap<String, f64>,
) -> Result<ProviderAchievement, ProviderError> {
    Ok(ProviderAchievement {
        id: achievement_id(&player.apiname)?,
        name: text(player.name.as_deref()),
        description: text(player.description.as_deref()),
        icon_url: Field::Unavailable,
        locked_icon_url: Field::Unavailable,
        is_secret: Field::Unavailable,
        score: Field::Unsupported,
        trophy_grade: Field::Unsupported,
        category: Field::Unavailable,
        global_unlock_rate: rarity(rates, &player.apiname),
        display_order: Field::Available(order),
        metadata: serde_json::Value::Object(serde_json::Map::new()),
    })
}

trait FieldExt<T> {
    fn or_else(self, other: impl FnOnce() -> Field<T>) -> Field<T>;
}

impl<T> FieldExt<T> for Field<T> {
    fn or_else(self, other: impl FnOnce() -> Field<T>) -> Field<T> {
        match self {
            Field::Available(value) => Field::Available(value),
            _ => other(),
        }
    }
}

/// One game's achievements and the player's unlocks.
pub(crate) fn snapshot(
    game: ProviderGameRef,
    schema: Vec<SchemaAchievement>,
    player: Vec<PlayerAchievement>,
    rates: &HashMap<String, f64>,
) -> Result<GameAchievementsSnapshot, ProviderError> {
    let by_name: HashMap<&str, &PlayerAchievement> = player
        .iter()
        .map(|entry| (entry.apiname.as_str(), entry))
        .collect();

    let mut achievements = Vec::with_capacity(schema.len().max(player.len()));
    let mut known = HashSet::new();
    for entry in &schema {
        if !known.insert(entry.name.as_str()) {
            continue;
        }
        let order = u32::try_from(achievements.len()).unwrap_or(u32::MAX);
        achievements.push(definition(
            entry,
            by_name.get(entry.name.as_str()).copied(),
            order,
            rates,
        )?);
    }
    for entry in &player {
        if known.insert(entry.apiname.as_str()) {
            let order = u32::try_from(achievements.len()).unwrap_or(u32::MAX);
            achievements.push(definition_from_player(entry, order, rates)?);
        }
    }

    let mut unlocked = HashSet::new();
    let mut unlocks = Vec::new();
    for entry in &player {
        if entry.achieved.is_set() && unlocked.insert(entry.apiname.as_str()) {
            unlocks.push(ProviderUnlock {
                achievement: achievement_id(&entry.apiname)?,
                variant: UnlockVariant::Standard,
                unlocked_at: timestamp(entry.unlocktime),
            });
        }
    }

    Ok(GameAchievementsSnapshot {
        game,
        achievements,
        unlocks,
        playtime_minutes: Field::Unsupported,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::Flag;

    #[test]
    fn unknown_times_are_not_the_epoch() {
        assert_eq!(timestamp(0), Field::Unavailable);
        assert_eq!(timestamp(-1), Field::Unavailable);
        assert!(matches!(timestamp(1_700_000_000), Field::Available(_)));
    }

    #[test]
    fn only_https_urls_are_kept() {
        assert!(matches!(
            https_url(Some("https://avatars.steamstatic.com/a.jpg")),
            Field::Available(_)
        ));
        assert_eq!(
            https_url(Some("http://example.org/a.jpg")),
            Field::Unavailable
        );
        assert_eq!(https_url(Some("javascript:alert(1)")), Field::Unavailable);
        assert_eq!(https_url(Some("")), Field::Unavailable);
    }

    #[test]
    fn app_icons_need_a_hexadecimal_hash() {
        assert!(matches!(app_icon(10, Some("0a1b2c")), Field::Available(_)));
        assert_eq!(app_icon(10, Some("../../evil")), Field::Unavailable);
        assert_eq!(app_icon(10, None), Field::Unavailable);
    }

    #[test]
    fn player_entries_missing_from_the_schema_are_still_defined() {
        let player = vec![PlayerAchievement {
            apiname: "NEW_ONE".into(),
            achieved: Flag::Int(1),
            unlocktime: 0,
            name: Some("New one".into()),
            description: None,
        }];
        let snapshot = snapshot(game_ref(1).unwrap(), Vec::new(), player, &HashMap::new()).unwrap();
        assert_eq!(snapshot.achievements.len(), 1);
        assert_eq!(
            snapshot.achievements[0].name,
            Field::Available("New one".into())
        );
        assert_eq!(snapshot.unlocks[0].unlocked_at, Field::Unavailable);
    }
}
