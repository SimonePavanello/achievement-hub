//! Collections: provider games that bundle several games, split by their mappings.

use std::collections::HashMap;

use ah_domain::{
    CollectionMapping, ExternalGameId, MappingError, MappingStatus, ProviderId, UnlockVariant,
};

use crate::progress::AchievementWithUnlocks;

/// Why the mappings could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    #[error("mapping {id}: {error}")]
    Invalid { id: String, error: MappingError },
    #[error("two mappings split the same game: {0} and {1}")]
    SameGame(String, String),
}

/// Every known collection mapping, by provider game.
#[derive(Debug, Default)]
pub struct CollectionCatalog {
    by_game: HashMap<(ProviderId, ExternalGameId), CollectionMapping>,
}

impl CollectionCatalog {
    /// Validates the mappings; at most one per provider game.
    pub fn new(mappings: Vec<CollectionMapping>) -> Result<Self, CatalogError> {
        let mut by_game = HashMap::with_capacity(mappings.len());
        for mapping in mappings {
            mapping.validate().map_err(|error| CatalogError::Invalid {
                id: mapping.id.clone(),
                error,
            })?;
            let key = (mapping.provider.clone(), mapping.provider_game_id.clone());
            if let Some(existing) = by_game.get(&key) {
                let existing: &CollectionMapping = existing;
                return Err(CatalogError::SameGame(existing.id.clone(), mapping.id));
            }
            by_game.insert(key, mapping);
        }
        Ok(Self { by_game })
    }

    /// The mapping of a provider game, if it is a known collection.
    pub fn get(&self, provider: &ProviderId, game: &ExternalGameId) -> Option<&CollectionMapping> {
        self.by_game.get(&(provider.clone(), game.clone()))
    }

    pub fn len(&self) -> usize {
        self.by_game.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_game.is_empty()
    }
}

/// One part of a split collection: a game of the mapping, or the rest of the collection
/// (`key` is `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionPart {
    pub key: Option<String>,
    pub title: String,
    /// Achievements the provider still lists (removed ones are not counted).
    pub achievements_total: u32,
    pub unlocked: u32,
}

/// A provider game split by its mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionView {
    pub mapping_id: String,
    pub version: String,
    pub status: MappingStatus,
    /// The mapping's games in order, then the rest of the collection when some achievements
    /// are not assigned.
    pub parts: Vec<CollectionPart>,
    /// Achievement IDs of the mapping that the provider does not list (the mapping is out of
    /// date for them).
    pub stale: u32,
}

/// Splits a game's achievements by its mapping.
pub fn split(
    mapping: &CollectionMapping,
    achievements: &[AchievementWithUnlocks],
) -> CollectionView {
    let listed: Vec<_> = achievements
        .iter()
        .filter(|item| !item.achievement.removed)
        .collect();
    let unlocked = |item: &AchievementWithUnlocks| {
        item.unlocks
            .iter()
            .any(|unlock| unlock.variant == UnlockVariant::Standard)
    };

    let mut parts: Vec<CollectionPart> = mapping
        .games
        .iter()
        .map(|game| CollectionPart {
            key: Some(game.key.clone()),
            title: game.title.clone(),
            achievements_total: 0,
            unlocked: 0,
        })
        .collect();
    let mut rest = CollectionPart {
        key: None,
        title: format!("{}: other achievements", mapping.title),
        achievements_total: 0,
        unlocked: 0,
    };
    for item in &listed {
        let part = mapping
            .games
            .iter()
            .position(|game| game.achievements.contains(&item.achievement.external_id))
            .map_or(&mut rest, |index| &mut parts[index]);
        part.achievements_total += 1;
        if unlocked(item) {
            part.unlocked += 1;
        }
    }
    if rest.achievements_total > 0 {
        parts.push(rest);
    }

    let stale = mapping
        .games
        .iter()
        .flat_map(|game| &game.achievements)
        .filter(|id| {
            !listed
                .iter()
                .any(|item| &item.achievement.external_id == *id)
        })
        .count();
    CollectionView {
        mapping_id: mapping.id.clone(),
        version: mapping.version.clone(),
        status: mapping.status,
        parts,
        stale: u32::try_from(stale).unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use ah_domain::{
        Achievement, AchievementId, CollectionGame, ExternalAchievementId, Field, ProviderGameId,
        Unlock,
    };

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
                    achievements: vec![id("B1"), id("GONE")],
                },
            ],
        }
    }

    fn item(external: &str, unlocked: bool, removed: bool) -> AchievementWithUnlocks {
        let achievement_id = AchievementId::new();
        AchievementWithUnlocks {
            achievement: Achievement {
                id: achievement_id,
                provider_game_id: ProviderGameId::new(),
                external_id: id(external),
                name: Field::Available(external.into()),
                description: Field::Unavailable,
                icon_url: Field::Unavailable,
                locked_icon_url: Field::Unavailable,
                is_secret: Field::Unavailable,
                score: Field::Unsupported,
                trophy_grade: Field::Unsupported,
                category: Field::Unavailable,
                global_unlock_rate: Field::Unavailable,
                display_order: Field::Unavailable,
                removed,
            },
            unlocks: if unlocked {
                vec![Unlock {
                    achievement_id,
                    variant: UnlockVariant::Standard,
                    unlocked_at: Field::Unavailable,
                }]
            } else {
                Vec::new()
            },
        }
    }

    #[test]
    fn splits_achievements_and_unlocks_per_game() {
        let view = split(
            &mapping(),
            &[
                item("A1", true, false),
                item("A2", true, false),
                item("B1", false, false),
                item("EXTRA", true, false),
                item("OLD", true, true),
            ],
        );
        let summary: Vec<_> = view
            .parts
            .iter()
            .map(|part| (part.key.clone(), part.achievements_total, part.unlocked))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some("spyro-the-dragon".into()), 2, 2),
                (Some("spyro-2".into()), 1, 0),
                (None, 1, 1),
            ],
            "unassigned achievements are kept; removed ones are not counted"
        );
        assert_eq!(
            view.parts[2].title,
            "Spyro Reignited Trilogy: other achievements"
        );
        assert_eq!(view.stale, 1, "GONE is not listed by the provider any more");
    }

    #[test]
    fn rejects_invalid_or_competing_mappings() {
        let catalog = CollectionCatalog::new(vec![mapping()]).unwrap();
        assert_eq!(catalog.len(), 1);
        assert!(
            catalog
                .get(
                    &ProviderId::new("steam").unwrap(),
                    &ExternalGameId::new("996580").unwrap()
                )
                .is_some()
        );

        let mut other = mapping();
        other.id = "another".into();
        assert!(matches!(
            CollectionCatalog::new(vec![mapping(), other]),
            Err(CatalogError::SameGame(..))
        ));
        let mut invalid = mapping();
        invalid.games[1].achievements.push(id("A1"));
        assert!(matches!(
            CollectionCatalog::new(vec![invalid]),
            Err(CatalogError::Invalid { .. })
        ));
    }
}
