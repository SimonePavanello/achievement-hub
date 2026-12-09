//! Provider-independent classification of achievements and unlocks.

use crate::macros::string_enum;

string_enum! {
    /// PlayStation-style trophy grade. Grades are categories, not a score: they are counted per
    /// grade and never converted into points.
    pub enum TrophyGrade {
        Bronze => "bronze",
        Silver => "silver",
        Gold => "gold",
        Platinum => "platinum",
    }
}

string_enum! {
    /// Role of an achievement in a game, when the provider classifies it
    /// (RetroAchievements does; Steam does not).
    pub enum AchievementCategory {
        /// Earned by progressing through the game.
        Progression => "progression",
        /// Earned by finishing the game.
        WinCondition => "win_condition",
        /// Can be permanently missed during a playthrough.
        Missable => "missable",
    }
}

string_enum! {
    /// How an achievement was unlocked. Most providers only know `Standard`; RetroAchievements
    /// also records `Hardcore` unlocks (no save states or cheats), which count separately.
    pub enum UnlockVariant {
        Standard => "standard",
        Hardcore => "hardcore",
    }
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

    #[test]
    fn text_form_round_trips() {
        for grade in TrophyGrade::ALL {
            assert_eq!(grade.as_str().parse::<TrophyGrade>().unwrap(), *grade);
        }
        let error = "diamond".parse::<TrophyGrade>().unwrap_err();
        assert_eq!(error.to_string(), "unknown TrophyGrade value \"diamond\"");
    }
}
