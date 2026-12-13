//! RetroAchievements responses to provider DTOs. Nothing is invented: a value the API does not
//! give is `Unavailable`, and data RetroAchievements never has (hidden achievements, trophy
//! grades) is `Unsupported`.

use std::collections::{BTreeSet, HashMap};

use ah_domain::{
    AchievementCategory, AwardKind, CompletionAward, Field, Percentage, ProviderId, Score,
    ScoreKind, UnlockVariant,
};
use ah_provider_sdk::ProviderError;
use ah_provider_sdk::model::{
    ExternalAccountId, ExternalAchievementId, ExternalGameId, GameAchievementsSnapshot,
    ProviderAchievement, ProviderGameRef, ProviderGameSummary, ProviderProfile, ProviderUnlock,
    ProviderUnlockEvent,
};
use chrono::{DateTime, NaiveDateTime, Utc};
use url::Url;

use crate::dto::{
    CompletionEntry, EarnedAchievement, GameAchievement, GameProgress, RecentlyPlayed, UserProfile,
};
use crate::{METRIC_POINTS, METRIC_RETROPOINTS, METRIC_SOFTCORE_POINTS, PROVIDER_ID};

fn invalid(reason: impl Into<String>) -> ProviderError {
    ProviderError::InvalidResponse {
        reason: reason.into(),
    }
}

fn text(value: Option<&str>) -> Field<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or(Field::Unavailable, |value| {
            Field::Available(value.to_owned())
        })
}

fn kind(metric: &str) -> ScoreKind {
    ScoreKind::new(
        ProviderId::new(PROVIDER_ID).expect("the RetroAchievements provider ID is valid"),
        metric,
    )
    .expect("the RetroAchievements metrics are valid")
}

/// Where the API's site-relative image paths are served from.
#[derive(Debug, Clone)]
pub(crate) struct Media {
    pub media_url: Url,
    pub site_url: Url,
}

impl Media {
    /// A site-relative image path (`/Images/…`, `/Badge/…`, `/UserPic/…`) on the media host.
    /// Anything else, including paths that could leave the directory, is `Unavailable`.
    fn image(&self, path: Option<&str>) -> Field<Url> {
        let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) else {
            return Field::Unavailable;
        };
        let Some(relative) = ["/Images/", "/Badge/", "/UserPic/"]
            .iter()
            .find_map(|prefix| path.strip_prefix(prefix).map(|name| (prefix, name)))
        else {
            return Field::Unavailable;
        };
        let (prefix, name) = relative;
        let safe = !name.is_empty()
            && !name.starts_with('.')
            && name
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-' | '.'));
        if !safe {
            return Field::Unavailable;
        }
        self.media_url
            .join(&format!("{}{name}", &prefix[1..]))
            .ok()
            .filter(|url| url.scheme() == "https")
            .map_or(Field::Unavailable, Field::Available)
    }

    /// An achievement badge, unlocked or locked (`_lock`).
    fn badge(&self, name: Option<&str>, locked: bool) -> Field<Url> {
        let Some(name) = name.map(str::trim).filter(|name| {
            !name.is_empty() && name.chars().all(|char| char.is_ascii_alphanumeric())
        }) else {
            return Field::Unavailable;
        };
        let suffix = if locked { "_lock" } else { "" };
        self.image(Some(&format!("/Badge/{name}{suffix}.png")))
    }

    /// The public profile page of a user.
    pub(crate) fn profile_page(&self, user: &str) -> Field<Url> {
        let mut url = self.site_url.clone();
        let Ok(mut segments) = url.path_segments_mut() else {
            return Field::Unavailable;
        };
        segments.pop_if_empty().extend(["user", user]);
        drop(segments);
        if url.scheme() == "https" {
            Field::Available(url)
        } else {
            Field::Unavailable
        }
    }
}

/// `YYYY-MM-DD HH:MM:SS` in UTC, as the API formats unlock times, or RFC 3339.
pub(crate) fn date(value: Option<&str>) -> Field<DateTime<Utc>> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Field::Unavailable;
    };
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S")
        .map(|naive| naive.and_utc())
        .or_else(|_| DateTime::parse_from_rfc3339(value).map(|at| at.with_timezone(&Utc)))
        .map_or(Field::Unavailable, Field::Available)
}

/// A ULID: 26 characters of Crockford base 32.
fn is_ulid(value: &str) -> bool {
    value.len() == 26
        && value
            .chars()
            .all(|char| char.is_ascii_digit() || char.is_ascii_uppercase())
}

pub(crate) fn account_id(ulid: &str) -> Result<ExternalAccountId, ProviderError> {
    if !is_ulid(ulid) {
        return Err(invalid("RetroAchievements returned an invalid user ULID"));
    }
    ExternalAccountId::new(ulid).map_err(|_| invalid("RetroAchievements returned an invalid ULID"))
}

pub(crate) fn display_name(profile: &UserProfile) -> String {
    let name = profile.user.trim();
    if name.is_empty() {
        profile.ulid.clone()
    } else {
        name.to_owned()
    }
}

pub(crate) fn profile(
    profile: &UserProfile,
    media: &Media,
) -> Result<ProviderProfile, ProviderError> {
    let totals = [
        (METRIC_POINTS, &profile.total_points),
        (METRIC_SOFTCORE_POINTS, &profile.total_softcore_points),
        (METRIC_RETROPOINTS, &profile.total_true_points),
    ];
    let score_totals = totals
        .into_iter()
        .filter_map(|(metric, value)| {
            value
                .as_ref()
                .and_then(|value| value.as_u64())
                .map(|value| Score::new(kind(metric), value))
        })
        .collect();
    let name = display_name(profile);
    Ok(ProviderProfile {
        external_id: account_id(&profile.ulid)?,
        avatar_url: media.image(profile.user_pic.as_deref()),
        profile_url: media.profile_page(&name),
        display_name: name,
        score_totals,
    })
}

pub(crate) fn game_ref(game_id: u64) -> Result<ProviderGameRef, ProviderError> {
    if game_id == 0 {
        return Err(invalid("RetroAchievements returned an invalid game ID"));
    }
    Ok(ProviderGameRef {
        external_id: ExternalGameId::new(game_id.to_string())
            .map_err(|_| invalid("RetroAchievements returned an invalid game ID"))?,
    })
}

fn count(value: Option<&crate::dto::Number>) -> Field<u32> {
    value
        .and_then(crate::dto::Number::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .map_or(Field::Unavailable, Field::Available)
}

/// The library: every game of the completion progress, with the last play time of the recently
/// played ones. Older games have no known last play time.
pub(crate) fn library(
    entries: Vec<CompletionEntry>,
    recent: &[RecentlyPlayed],
    media: &Media,
) -> Result<Vec<ProviderGameSummary>, ProviderError> {
    let last_played: HashMap<u64, Field<DateTime<Utc>>> = recent
        .iter()
        .map(|game| (game.game_id, date(game.last_played.as_deref())))
        .collect();
    let mut seen = BTreeSet::new();
    let mut games = Vec::with_capacity(entries.len());
    for entry in entries {
        // Pages are computed on a list that can change between requests.
        if !seen.insert(entry.game_id) {
            continue;
        }
        let title = entry
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map_or_else(
                || format!("RetroAchievements game {}", entry.game_id),
                str::to_owned,
            );
        games.push(ProviderGameSummary {
            game: game_ref(entry.game_id)?,
            title,
            platform: text(entry.console_name.as_deref()),
            icon_url: media.image(entry.image_icon.as_deref()),
            cover_url: Field::Unavailable,
            // Reported per game by GetGameInfoAndUserProgress only: see `snapshot`.
            playtime_minutes: Field::Unsupported,
            last_played_at: last_played
                .get(&entry.game_id)
                .cloned()
                .unwrap_or(Field::Unavailable),
            achievements_total: count(entry.max_possible.as_ref()),
            achievements_unlocked: count(entry.num_awarded.as_ref()),
            completion_award: award(
                entry.highest_award_kind.as_deref(),
                entry.highest_award_date.as_deref(),
            ),
        });
    }
    Ok(games)
}

/// The highest award of a game: `Unavailable` while the user has none. An award kind this
/// version does not know is left out rather than guessed.
fn award(kind: Option<&str>, date_text: Option<&str>) -> Field<CompletionAward> {
    let Some(kind) = kind.map(str::trim).filter(|kind| !kind.is_empty()) else {
        return Field::Unavailable;
    };
    let kind = match kind {
        "beaten-softcore" => AwardKind::BeatenSoftcore,
        "beaten-hardcore" => AwardKind::BeatenHardcore,
        "completed" => AwardKind::Completed,
        "mastered" => AwardKind::Mastered,
        other => {
            tracing::warn!(kind = other, "unknown RetroAchievements award kind");
            return Field::Unavailable;
        }
    };
    Field::Available(CompletionAward {
        kind,
        awarded_at: date(date_text).value().copied(),
    })
}

/// Seconds to whole minutes, rounded to the nearest.
fn minutes(seconds: Option<&crate::dto::Number>) -> Field<u64> {
    seconds
        .and_then(crate::dto::Number::as_u64)
        .map_or(Field::Unavailable, |seconds| {
            Field::Available(seconds.saturating_add(30) / 60)
        })
}

fn category(kind: Option<&str>) -> Field<AchievementCategory> {
    kind.and_then(|kind| kind.trim().parse().ok())
        .map_or(Field::Unavailable, Field::Available)
}

fn achievement(
    item: &GameAchievement,
    players: Option<u64>,
    media: &Media,
) -> Result<ProviderAchievement, ProviderError> {
    let id = ExternalAchievementId::new(item.id.to_string())
        .map_err(|_| invalid("RetroAchievements returned an invalid achievement ID"))?;
    let awarded = item
        .num_awarded
        .as_ref()
        .and_then(crate::dto::Number::as_u64);
    let rate = match (awarded, players) {
        (Some(awarded), Some(players)) if players > 0 => {
            Percentage::from_ratio(awarded.min(players), players)
        }
        _ => None,
    };
    let retropoints = item
        .true_ratio
        .as_ref()
        .and_then(crate::dto::Number::as_u64);
    let hardcore = item
        .num_awarded_hardcore
        .as_ref()
        .and_then(crate::dto::Number::as_u64);
    Ok(ProviderAchievement {
        id,
        name: text(item.title.as_deref()),
        description: text(item.description.as_deref()),
        icon_url: media.badge(item.badge_name.as_deref(), false),
        locked_icon_url: media.badge(item.badge_name.as_deref(), true),
        // RetroAchievements shows every achievement and its description.
        is_secret: Field::Unsupported,
        score: item
            .points
            .as_ref()
            .and_then(crate::dto::Number::as_u64)
            .map_or(Field::Unavailable, |points| {
                Field::Available(Score::new(kind(METRIC_POINTS), points))
            }),
        trophy_grade: Field::Unsupported,
        category: category(item.kind.as_deref()),
        global_unlock_rate: rate.map_or(Field::Unavailable, Field::Available),
        display_order: count(item.display_order.as_ref()),
        metadata: serde_json::json!({
            "retroachievements": {
                "retropoints": retropoints,
                "unlocks_hardcore": hardcore,
            }
        }),
    })
}

/// A game's achievements, in display order, and the user's unlocks in both modes.
pub(crate) fn snapshot(
    game: ProviderGameRef,
    progress: &GameProgress,
    media: &Media,
) -> Result<GameAchievementsSnapshot, ProviderError> {
    if game.external_id.as_str() != progress.id.to_string() {
        return Err(invalid("RetroAchievements answered for another game"));
    }
    let players = progress
        .num_distinct_players
        .as_ref()
        .and_then(crate::dto::Number::as_u64);
    let mut items: Vec<&GameAchievement> = progress.achievements.values().collect();
    items.sort_by_key(|item| {
        (
            item.display_order
                .as_ref()
                .and_then(crate::dto::Number::as_u64)
                .unwrap_or(u64::MAX),
            item.id,
        )
    });

    let mut achievements = Vec::with_capacity(items.len());
    let mut unlocks = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items {
        if !seen.insert(item.id) {
            continue;
        }
        let definition = achievement(item, players, media)?;
        // An unlock in hardcore is also an unlock: `DateEarned` is set in both cases.
        let standard = date(item.date_earned.as_deref());
        let hardcore = date(item.date_earned_hardcore.as_deref());
        let earned = item.date_earned.is_some() || item.date_earned_hardcore.is_some();
        if earned {
            unlocks.push(ProviderUnlock {
                achievement: definition.id.clone(),
                variant: UnlockVariant::Standard,
                unlocked_at: if item.date_earned.is_some() {
                    standard
                } else {
                    hardcore.clone()
                },
            });
        }
        if item.date_earned_hardcore.is_some() {
            unlocks.push(ProviderUnlock {
                achievement: definition.id.clone(),
                variant: UnlockVariant::Hardcore,
                unlocked_at: hardcore,
            });
        }
        achievements.push(definition);
    }
    Ok(GameAchievementsSnapshot {
        game,
        achievements,
        unlocks,
        playtime_minutes: minutes(progress.user_total_playtime.as_ref()),
    })
}

/// Unlocks of the date-range feed. A hardcore unlock is also a standard unlock.
pub(crate) fn unlock_events(
    earned: Vec<EarnedAchievement>,
) -> Result<Vec<ProviderUnlockEvent>, ProviderError> {
    let mut events = Vec::with_capacity(earned.len());
    let mut seen = BTreeSet::new();
    for entry in earned {
        let game = game_ref(entry.game_id)?;
        let achievement = ExternalAchievementId::new(entry.achievement_id.to_string())
            .map_err(|_| invalid("RetroAchievements returned an invalid achievement ID"))?;
        let at = date(Some(&entry.date));
        let hardcore = entry.hardcore_mode.is_some_and(crate::dto::Flag::is_set);
        let variants: &[UnlockVariant] = if hardcore {
            &[UnlockVariant::Standard, UnlockVariant::Hardcore]
        } else {
            &[UnlockVariant::Standard]
        };
        for variant in variants {
            if !seen.insert((entry.achievement_id, variant.as_str())) {
                continue;
            }
            events.push(ProviderUnlockEvent {
                game: game.clone(),
                unlock: ProviderUnlock {
                    achievement: achievement.clone(),
                    variant: *variant,
                    unlocked_at: at.clone(),
                },
            });
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media() -> Media {
        Media {
            media_url: Url::parse("https://media.retroachievements.org/").unwrap(),
            site_url: Url::parse("https://retroachievements.org/").unwrap(),
        }
    }

    #[test]
    fn builds_image_urls_only_from_known_relative_paths() {
        let media = media();
        assert_eq!(
            media.image(Some("/Images/067895.png")),
            Field::Available(
                Url::parse("https://media.retroachievements.org/Images/067895.png").unwrap()
            )
        );
        assert_eq!(
            media.badge(Some("250336"), true),
            Field::Available(
                Url::parse("https://media.retroachievements.org/Badge/250336_lock.png").unwrap()
            )
        );
        for path in [
            "/Images/../secret.png",
            "/Other/1.png",
            "https://evil.example/x.png",
            "/Images/",
            "/Images/a/b.png",
        ] {
            assert_eq!(media.image(Some(path)), Field::Unavailable, "{path}");
        }
        assert_eq!(media.badge(Some("../1"), false), Field::Unavailable);
        assert_eq!(
            media.profile_page("Sample User").value().map(Url::as_str),
            Some("https://retroachievements.org/user/Sample%20User")
        );
    }

    #[test]
    fn reads_unlock_times_as_utc() {
        assert_eq!(
            date(Some("2016-03-12 17:47:29"))
                .value()
                .map(ToString::to_string),
            Some("2016-03-12 17:47:29 UTC".to_owned())
        );
        assert_eq!(
            date(Some("2023-10-27T02:52:34+00:00"))
                .value()
                .map(ToString::to_string),
            Some("2023-10-27 02:52:34 UTC".to_owned())
        );
        assert_eq!(date(Some("yesterday")), Field::Unavailable);
        assert_eq!(date(None), Field::Unavailable);
    }

    #[test]
    fn accepts_only_ulids_as_account_ids() {
        assert!(account_id("00003EMFWR7XB8SDPEHB3K56ZQ").is_ok());
        assert!(account_id("SampleUser").is_err());
        assert!(account_id("00003emfwr7xb8sdpehb3k56zq").is_err());
    }

    #[test]
    fn reads_award_kinds_and_rounds_playtime() {
        assert_eq!(award(None, None), Field::Unavailable);
        assert_eq!(
            award(Some("beaten-hardcore"), Some("2023-10-27T02:52:34+00:00")),
            Field::Available(CompletionAward {
                kind: AwardKind::BeatenHardcore,
                awarded_at: Some("2023-10-27T02:52:34Z".parse().unwrap()),
            })
        );
        assert_eq!(
            award(Some("legendary"), None),
            Field::Unavailable,
            "an unknown kind is not guessed"
        );
        let seconds = |value: u64| crate::dto::Number::Value(value.into());
        assert_eq!(minutes(Some(&seconds(0))), Field::Available(0));
        assert_eq!(minutes(Some(&seconds(29))), Field::Available(0));
        assert_eq!(minutes(Some(&seconds(90))), Field::Available(2));
        assert_eq!(minutes(None), Field::Unavailable);
    }

    #[test]
    fn reads_the_achievement_type_as_sent_and_as_documented() {
        let sent: GameAchievement =
            serde_json::from_str(r#"{"ID": 1, "Type": "missable"}"#).unwrap();
        let documented: GameAchievement =
            serde_json::from_str(r#"{"ID": 1, "type": "missable"}"#).unwrap();
        assert_eq!(sent.kind.as_deref(), Some("missable"));
        assert_eq!(documented.kind.as_deref(), Some("missable"));
    }
}
