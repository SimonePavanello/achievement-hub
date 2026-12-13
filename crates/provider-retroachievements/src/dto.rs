//! RetroAchievements Web API response bodies, as documented at
//! <https://api-docs.retroachievements.org/> and in the API sources of RAWeb.
//!
//! Parsing is tolerant where the API is known to vary (numbers sent as strings, flags sent as
//! `0`/`1` or booleans, missing or null values), and strict about the identifiers the mapping
//! relies on.

use std::collections::BTreeMap;

use serde::Deserialize;

/// A number sent either as a JSON number or as a string (`"12"`).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum Number {
    Value(serde_json::Number),
    Text(String),
}

impl Number {
    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Value(value) => value.as_u64(),
            Self::Text(text) => text.trim().parse().ok(),
        }
    }
}

/// A flag sent as `0`/`1` or as a boolean.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(untagged)]
pub(crate) enum Flag {
    Bool(bool),
    Int(i64),
}

impl Flag {
    pub(crate) fn is_set(self) -> bool {
        match self {
            Self::Bool(value) => value,
            Self::Int(value) => value != 0,
        }
    }
}

/// `API_GetUserProfile`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct UserProfile {
    /// Display name; it can change.
    pub user: String,
    /// Stable, queryable identifier.
    #[serde(rename = "ULID")]
    pub ulid: String,
    pub user_pic: Option<String>,
    /// Hardcore points.
    pub total_points: Option<Number>,
    pub total_softcore_points: Option<Number>,
    /// RetroPoints.
    pub total_true_points: Option<Number>,
}

/// `API_GetUserCompletionProgress`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CompletionProgress {
    pub total: u64,
    #[serde(default)]
    pub results: Vec<CompletionEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CompletionEntry {
    #[serde(rename = "GameID")]
    pub game_id: u64,
    pub title: Option<String>,
    pub image_icon: Option<String>,
    pub console_name: Option<String>,
    /// Published achievements of the game.
    pub max_possible: Option<Number>,
    /// Achievements the user earned in either mode.
    pub num_awarded: Option<Number>,
    /// `mastered`, `completed`, `beaten-hardcore`, `beaten-softcore` or null.
    pub highest_award_kind: Option<String>,
    /// ISO 8601, when the award was granted.
    pub highest_award_date: Option<String>,
}

/// `API_GetUserRecentlyPlayedGames`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct RecentlyPlayed {
    #[serde(rename = "GameID")]
    pub game_id: u64,
    /// `YYYY-MM-DD HH:MM:SS`, UTC.
    pub last_played: Option<String>,
}

/// `API_GetGameInfoAndUserProgress`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct GameProgress {
    #[serde(rename = "ID")]
    pub id: u64,
    pub num_distinct_players: Option<Number>,
    /// Time the user spent in the game, in seconds.
    pub user_total_playtime: Option<Number>,
    /// Keyed by achievement ID; `{}` for games without achievements.
    #[serde(default)]
    pub achievements: BTreeMap<String, GameAchievement>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct GameAchievement {
    #[serde(rename = "ID")]
    pub id: u64,
    pub title: Option<String>,
    pub description: Option<String>,
    pub points: Option<Number>,
    /// RetroPoints.
    pub true_ratio: Option<Number>,
    pub badge_name: Option<String>,
    /// `progression`, `win_condition`, `missable` or null. The API sends `Type`; its
    /// documentation shows `type`.
    #[serde(rename = "Type", alias = "type")]
    pub kind: Option<String>,
    pub num_awarded: Option<Number>,
    pub num_awarded_hardcore: Option<Number>,
    pub display_order: Option<Number>,
    /// Set when the user earned it, in either mode. `YYYY-MM-DD HH:MM:SS`, UTC.
    pub date_earned: Option<String>,
    /// Set when the user earned it in hardcore.
    pub date_earned_hardcore: Option<String>,
}

/// One entry of `API_GetAchievementsEarnedBetween`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct EarnedAchievement {
    /// `YYYY-MM-DD HH:MM:SS`, UTC.
    pub date: String,
    pub hardcore_mode: Option<Flag>,
    #[serde(rename = "AchievementID")]
    pub achievement_id: u64,
    #[serde(rename = "GameID")]
    pub game_id: u64,
}
