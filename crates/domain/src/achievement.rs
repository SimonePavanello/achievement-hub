//! Provider-independent classification of achievements and unlocks.

use serde::{Deserialize, Serialize};

/// PlayStation-style trophy grade. Grades are categories, not a score: they are counted per
/// grade and never converted into points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrophyGrade {
    Bronze,
    Silver,
    Gold,
    Platinum,
}

/// Role of an achievement in a game, when the provider classifies it
/// (RetroAchievements does; Steam does not).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementCategory {
    /// Earned by progressing through the game.
    Progression,
    /// Earned by finishing the game.
    WinCondition,
    /// Can be permanently missed during a playthrough.
    Missable,
}

/// How an achievement was unlocked. Most providers only know `Standard`; RetroAchievements also
/// records `Hardcore` unlocks (no save states or cheats), which count separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnlockVariant {
    Standard,
    Hardcore,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_in_snake_case() {
        assert_eq!(
            serde_json::to_string(&AchievementCategory::WinCondition).unwrap(),
            "\"win_condition\""
        );
        assert_eq!(
            serde_json::to_string(&TrophyGrade::Platinum).unwrap(),
            "\"platinum\""
        );
        assert_eq!(
            serde_json::to_string(&UnlockVariant::Hardcore).unwrap(),
            "\"hardcore\""
        );
    }
}
