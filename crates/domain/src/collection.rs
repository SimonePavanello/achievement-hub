//! Collection mappings: how one provider game that bundles several games (Kingdom Hearts HD
//! 1.5+2.5 ReMIX, Spyro Reignited Trilogy) splits into those games.
//!
//! A mapping assigns the provider's stable achievement IDs to logical games. It never uses display
//! names, so it survives renames and translations. Achievements that no game claims are kept as
//! "the rest of the collection", never dropped.

use std::collections::HashSet;

use crate::external::{ExternalAchievementId, ExternalGameId};
use crate::macros::string_enum;
use crate::provider::ProviderId;

string_enum! {
    /// How far a mapping can be trusted.
    pub enum MappingStatus {
        /// Inferred from the achievement data; to be reviewed.
        Draft => "draft",
        /// The provider states the split itself, or a person reviewed it.
        Confirmed => "confirmed",
    }
}

/// Key of the part that holds the achievements no game of the mapping claims.
pub const OTHER_PART: &str = "other";

/// A game inside a collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionGame {
    /// Stable key, unique in the mapping (lowercase letters, digits and dashes).
    pub key: String,
    pub title: String,
    pub achievements: Vec<ExternalAchievementId>,
}

/// How a provider game splits into the games it bundles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionMapping {
    /// Stable ID, for example `kingdom-hearts-hd-1-5-2-5-remix`.
    pub id: String,
    /// Semantic version of the mapping.
    pub version: String,
    pub status: MappingStatus,
    pub provider: ProviderId,
    pub provider_game_id: ExternalGameId,
    pub title: String,
    pub games: Vec<CollectionGame>,
}

/// Why a mapping is rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MappingError {
    #[error("the mapping ID or a game key is not lowercase letters, digits and dashes: {0:?}")]
    InvalidKey(String),
    #[error("the version is not a semantic version (major.minor.patch): {0:?}")]
    InvalidVersion(String),
    #[error("a mapping needs a title and at least two games")]
    TooFewGames,
    #[error("game {0:?} has no title or no achievements")]
    EmptyGame(String),
    #[error("game key {0:?} is reserved for the achievements no game claims")]
    ReservedKey(String),
    #[error("game key {0:?} appears twice")]
    DuplicateKey(String),
    #[error("achievement {0} is assigned twice")]
    DuplicateAchievement(String),
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 100
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !key.starts_with('-')
        && !key.ends_with('-')
}

fn valid_version(version: &str) -> bool {
    let parts: Vec<_> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

impl CollectionMapping {
    /// Checks the mapping's structure: keys, version, games, and that no achievement is
    /// assigned twice.
    pub fn validate(&self) -> Result<(), MappingError> {
        if !valid_key(&self.id) {
            return Err(MappingError::InvalidKey(self.id.clone()));
        }
        if !valid_version(&self.version) {
            return Err(MappingError::InvalidVersion(self.version.clone()));
        }
        if self.title.trim().is_empty() || self.games.len() < 2 {
            return Err(MappingError::TooFewGames);
        }
        let mut keys = HashSet::new();
        let mut achievements = HashSet::new();
        for game in &self.games {
            if !valid_key(&game.key) {
                return Err(MappingError::InvalidKey(game.key.clone()));
            }
            if game.key == OTHER_PART {
                return Err(MappingError::ReservedKey(game.key.clone()));
            }
            if game.title.trim().is_empty() || game.achievements.is_empty() {
                return Err(MappingError::EmptyGame(game.key.clone()));
            }
            if !keys.insert(game.key.as_str()) {
                return Err(MappingError::DuplicateKey(game.key.clone()));
            }
            for achievement in &game.achievements {
                if !achievements.insert(achievement) {
                    return Err(MappingError::DuplicateAchievement(achievement.to_string()));
                }
            }
        }
        Ok(())
    }

    /// The game an achievement belongs to, if the mapping assigns it.
    pub fn game_of(&self, achievement: &ExternalAchievementId) -> Option<&CollectionGame> {
        self.games
            .iter()
            .find(|game| game.achievements.contains(achievement))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> ExternalAchievementId {
        ExternalAchievementId::new(value).unwrap()
    }

    fn mapping() -> CollectionMapping {
        CollectionMapping {
            id: "spyro-reignited-trilogy".into(),
            version: "1.0.0".into(),
            status: MappingStatus::Draft,
            provider: ProviderId::new("steam").unwrap(),
            provider_game_id: ExternalGameId::new("996580").unwrap(),
            title: "Spyro Reignited Trilogy".into(),
            games: vec![
                CollectionGame {
                    key: "spyro-the-dragon".into(),
                    title: "Spyro the Dragon".into(),
                    achievements: vec![id("A1"), id("A2")],
                },
                CollectionGame {
                    key: "spyro-2".into(),
                    title: "Spyro 2".into(),
                    achievements: vec![id("B1")],
                },
            ],
        }
    }

    #[test]
    fn accepts_a_well_formed_mapping_and_finds_each_game() {
        let mapping = mapping();
        mapping.validate().unwrap();
        assert_eq!(
            mapping.game_of(&id("B1")).map(|game| game.key.as_str()),
            Some("spyro-2")
        );
        assert_eq!(mapping.game_of(&id("C9")), None, "unassigned, not dropped");
    }

    #[test]
    fn rejects_ambiguous_or_malformed_mappings() {
        let mut twice = mapping();
        twice.games[1].achievements.push(id("A1"));
        assert_eq!(
            twice.validate(),
            Err(MappingError::DuplicateAchievement("A1".into()))
        );

        let mut same_key = mapping();
        same_key.games[1].key = "spyro-the-dragon".into();
        assert_eq!(
            same_key.validate(),
            Err(MappingError::DuplicateKey("spyro-the-dragon".into()))
        );

        let mut bad_key = mapping();
        bad_key.games[0].key = "Spyro 1".into();
        assert!(matches!(
            bad_key.validate(),
            Err(MappingError::InvalidKey(_))
        ));

        let mut bad_version = mapping();
        bad_version.version = "1.0".into();
        assert!(matches!(
            bad_version.validate(),
            Err(MappingError::InvalidVersion(_))
        ));

        let mut reserved = mapping();
        reserved.games[1].key = OTHER_PART.into();
        assert_eq!(
            reserved.validate(),
            Err(MappingError::ReservedKey("other".into()))
        );

        let mut single = mapping();
        single.games.truncate(1);
        assert_eq!(single.validate(), Err(MappingError::TooFewGames));

        let mut empty = mapping();
        empty.games[1].achievements.clear();
        assert_eq!(
            empty.validate(),
            Err(MappingError::EmptyGame("spyro-2".into()))
        );
    }
}
