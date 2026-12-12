//! Steam Web API response bodies, as documented by Valve.
//!
//! Parsing is tolerant where Steam is known to vary (numbers sent as strings, flags sent as
//! `0`/`1` or booleans, missing arrays), and strict about the identifiers the mapping relies on.

use serde::Deserialize;

/// A number Steam sends either as a JSON number or as a string (`"12.5"`).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum Number {
    Value(f64),
    Text(String),
}

impl Number {
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Value(value) => Some(*value),
            Self::Text(text) => text.trim().parse().ok(),
        }
    }
}

/// A flag Steam sends as `0`/`1` or as a boolean.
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

// --- ISteamUser/GetPlayerSummaries/v2 ---------------------------------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct PlayerSummariesEnvelope {
    pub response: PlayerSummaries,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlayerSummaries {
    #[serde(default)]
    pub players: Vec<PlayerSummary>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PlayerSummary {
    pub steamid: String,
    pub personaname: Option<String>,
    pub profileurl: Option<String>,
    pub avatarfull: Option<String>,
}

// --- IPlayerService/GetOwnedGames/v1 ----------------------------------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct OwnedGamesEnvelope {
    pub response: OwnedGamesResponse,
}

/// `game_count` is absent when the profile's game details are not public.
#[derive(Debug, Deserialize)]
pub(crate) struct OwnedGamesResponse {
    pub game_count: Option<u32>,
    #[serde(default)]
    pub games: Vec<OwnedGame>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct OwnedGame {
    pub appid: u32,
    pub name: Option<String>,
    /// Minutes.
    #[serde(default)]
    pub playtime_forever: u64,
    pub img_icon_url: Option<String>,
    /// Unix seconds; `0` when unknown.
    #[serde(default)]
    pub rtime_last_played: i64,
}

// --- ISteamUserStats/GetSchemaForGame/v2 ------------------------------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct SchemaEnvelope {
    #[serde(default)]
    pub game: SchemaGame,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SchemaGame {
    #[serde(rename = "availableGameStats")]
    pub available_game_stats: Option<AvailableGameStats>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct AvailableGameStats {
    #[serde(default)]
    pub achievements: Vec<SchemaAchievement>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SchemaAchievement {
    /// The API name, the achievement's stable identifier.
    pub name: String,
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
    /// Absent for most hidden achievements.
    pub description: Option<String>,
    pub hidden: Option<Flag>,
    pub icon: Option<String>,
    pub icongray: Option<String>,
}

// --- ISteamUserStats/GetPlayerAchievements/v1 -------------------------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct PlayerStatsEnvelope {
    pub playerstats: PlayerStats,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlayerStats {
    pub success: Option<bool>,
    pub error: Option<String>,
    pub achievements: Option<Vec<PlayerAchievement>>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PlayerAchievement {
    pub apiname: String,
    pub achieved: Flag,
    /// Unix seconds; `0` when unlocked at an unknown time.
    #[serde(default)]
    pub unlocktime: i64,
    pub name: Option<String>,
    pub description: Option<String>,
}

// --- ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2 ---------------------------------

#[derive(Debug, Deserialize)]
pub(crate) struct GlobalPercentagesEnvelope {
    pub achievementpercentages: Option<GlobalPercentages>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct GlobalPercentages {
    #[serde(default)]
    pub achievements: Vec<GlobalPercentage>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GlobalPercentage {
    pub name: String,
    pub percent: Number,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_sent_as_strings_and_flags_sent_as_booleans() {
        let percentages: GlobalPercentages = serde_json::from_str(
            r#"{"achievements":[{"name":"A","percent":"12.5"},{"name":"B","percent":3.25}]}"#,
        )
        .unwrap();
        let values: Vec<_> = percentages
            .achievements
            .iter()
            .map(|entry| entry.percent.as_f64())
            .collect();
        assert_eq!(values, vec![Some(12.5), Some(3.25)]);

        let unlock: PlayerAchievement =
            serde_json::from_str(r#"{"apiname":"A","achieved":true}"#).unwrap();
        assert!(unlock.achieved.is_set());
        assert_eq!(unlock.unlocktime, 0);
    }
}
