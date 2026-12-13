//! Games and achievements, and how stored values become `Field`s again.
//!
//! Storage keeps optional provider data as nullable columns. A `NULL` can mean "unavailable" or
//! "unsupported"; which one depends on the provider's capabilities. The `*Record` types hold
//! values as stored, and `resolve` turns them back into the domain view with explicit
//! [`Field`] states using [`FieldSupport`].

use chrono::{DateTime, Utc};

use crate::achievement::{AchievementCategory, TrophyGrade, UnlockVariant};
use crate::external::{ExternalAchievementId, ExternalGameId};
use crate::field::Field;
use crate::ids::{AchievementId, GameId, ProviderGameId};
use crate::macros::string_enum;
use crate::percentage::Percentage;
use crate::provider::ProviderId;
use crate::score::Score;

/// Lower-cases a title and keeps only letters and digits separated by single spaces, so
/// "The Witcher® 3: Wild Hunt" and "the witcher 3 wild hunt" compare equal. Used for match
/// *suggestions* only: titles never link games automatically.
pub fn normalize_title(title: &str) -> String {
    let mut normalized = String::with_capacity(title.len());
    let mut pending_space = false;
    for character in title.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() {
            if pending_space && !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push(character);
            pending_space = false;
        } else if !matches!(
            character,
            '\u{2122}' | '\u{00ae}' | '\u{00a9}' | '\'' | '\u{2019}'
        ) {
            pending_space = true;
        }
    }
    normalized
}

/// A canonical, provider-independent game that groups several provider games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub id: GameId,
    pub title: String,
    pub normalized_title: String,
}

impl Game {
    /// Creates a canonical game. Returns `None` for a title without letters or digits.
    pub fn new(title: impl Into<String>) -> Option<Self> {
        let title = title.into().trim().to_owned();
        let normalized_title = normalize_title(&title);
        (!normalized_title.is_empty()).then(|| Self {
            id: GameId::new(),
            title,
            normalized_title,
        })
    }
}

string_enum! {
    /// Why a provider game is linked to a canonical game.
    pub enum GameLinkSource {
        /// Both games share a reliable external identifier.
        Identifier => "identifier",
        /// A user accepted a metadata-based suggestion.
        SuggestionAccepted => "suggestion_accepted",
        /// A user linked the games by hand.
        Manual => "manual",
    }
}

/// A game as one provider knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderGame {
    pub id: ProviderGameId,
    pub provider: ProviderId,
    pub external_id: ExternalGameId,
    pub title: String,
    pub platform: Option<String>,
    pub icon_url: Option<String>,
    pub cover_url: Option<String>,
    /// The canonical game, when linked, and why.
    pub game: Option<(GameId, GameLinkSource)>,
    /// When the achievement definitions were last synchronized.
    pub schema_synced_at: Option<DateTime<Utc>>,
}

/// Which optional fields a provider supplies, derived from its capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldSupport {
    pub hidden_achievements: bool,
    pub achievement_points: bool,
    pub trophy_grades: bool,
    pub global_rarity: bool,
    pub unlock_timestamps: bool,
    pub hardcore_mode: bool,
    pub playtime: bool,
    pub completion_awards: bool,
}

/// An achievement as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct AchievementRecord {
    pub id: AchievementId,
    pub provider_game_id: ProviderGameId,
    pub external_id: ExternalAchievementId,
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon_url: Option<String>,
    pub locked_icon_url: Option<String>,
    pub is_secret: Option<bool>,
    pub score: Option<Score>,
    pub trophy_grade: Option<TrophyGrade>,
    pub category: Option<AchievementCategory>,
    pub global_unlock_rate: Option<Percentage>,
    pub display_order: Option<u32>,
    /// Set when the provider no longer lists the achievement. Unlocks are kept as history.
    pub removed_at: Option<DateTime<Utc>>,
}

/// An achievement with explicit availability for every optional field.
#[derive(Debug, Clone, PartialEq)]
pub struct Achievement {
    pub id: AchievementId,
    pub provider_game_id: ProviderGameId,
    pub external_id: ExternalAchievementId,
    pub name: Field<String>,
    pub description: Field<String>,
    pub icon_url: Field<String>,
    pub locked_icon_url: Field<String>,
    pub is_secret: Field<bool>,
    pub score: Field<Score>,
    pub trophy_grade: Field<TrophyGrade>,
    pub category: Field<AchievementCategory>,
    pub global_unlock_rate: Field<Percentage>,
    pub display_order: Field<u32>,
    pub removed: bool,
}

impl Achievement {
    /// Rebuilds the domain view of a stored achievement. A stored achievement was synchronized,
    /// so a missing value is `Unavailable` when supported and `Unsupported` otherwise.
    pub fn resolve(record: AchievementRecord, support: &FieldSupport) -> Self {
        Self {
            id: record.id,
            provider_game_id: record.provider_game_id,
            external_id: record.external_id,
            name: Field::from_option(record.name),
            description: Field::from_option(record.description),
            icon_url: Field::from_option(record.icon_url),
            locked_icon_url: Field::from_option(record.locked_icon_url),
            is_secret: Field::resolve(support.hidden_achievements, true, record.is_secret),
            score: Field::resolve(support.achievement_points, true, record.score),
            trophy_grade: Field::resolve(support.trophy_grades, true, record.trophy_grade),
            category: Field::from_option(record.category),
            global_unlock_rate: Field::resolve(
                support.global_rarity,
                true,
                record.global_unlock_rate,
            ),
            display_order: Field::from_option(record.display_order),
            removed: record.removed_at.is_some(),
        }
    }
}

/// An unlock as stored. A row means "unlocked"; locked achievements have no row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockRecord {
    pub achievement_id: AchievementId,
    pub variant: UnlockVariant,
    pub unlocked_at: Option<DateTime<Utc>>,
}

/// An unlock with explicit availability of its timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unlock {
    pub achievement_id: AchievementId,
    pub variant: UnlockVariant,
    pub unlocked_at: Field<DateTime<Utc>>,
}

impl Unlock {
    /// Rebuilds the domain view of a stored unlock.
    pub fn resolve(record: UnlockRecord, support: &FieldSupport) -> Self {
        Self {
            achievement_id: record.achievement_id,
            variant: record.variant,
            unlocked_at: Field::resolve(support.unlock_timestamps, true, record.unlocked_at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::ScoreKind;

    #[test]
    fn normalizes_titles_for_suggestions() {
        assert_eq!(
            normalize_title("The Witcher® 3: Wild Hunt"),
            "the witcher 3 wild hunt"
        );
        assert_eq!(
            normalize_title("  KINGDOM HEARTS -HD 1.5+2.5 ReMIX-  "),
            "kingdom hearts hd 1 5 2 5 remix"
        );
        assert_eq!(normalize_title("Assassin’s Creed™"), "assassins creed");
        assert_eq!(normalize_title("Pokémon Émeraude"), "pokémon émeraude");
        assert_eq!(normalize_title("---"), "");
    }

    #[test]
    fn canonical_games_need_a_meaningful_title() {
        let game = Game::new(" Celeste ").unwrap();
        assert_eq!(game.title, "Celeste");
        assert_eq!(game.normalized_title, "celeste");
        assert!(Game::new("™").is_none());
    }

    fn record() -> AchievementRecord {
        AchievementRecord {
            id: AchievementId::new(),
            provider_game_id: ProviderGameId::new(),
            external_id: ExternalAchievementId::new("ACH_WIN").unwrap(),
            name: Some("Winner".into()),
            description: None,
            icon_url: None,
            locked_icon_url: None,
            is_secret: None,
            score: None,
            trophy_grade: None,
            category: None,
            global_unlock_rate: None,
            display_order: Some(3),
            removed_at: None,
        }
    }

    #[test]
    fn missing_values_are_unsupported_or_unavailable_by_capability() {
        let steam_like = FieldSupport {
            hidden_achievements: true,
            global_rarity: true,
            unlock_timestamps: true,
            ..FieldSupport::default()
        };
        let achievement = Achievement::resolve(record(), &steam_like);

        assert_eq!(achievement.name, Field::Available("Winner".into()));
        assert_eq!(achievement.description, Field::Unavailable);
        assert_eq!(achievement.is_secret, Field::Unavailable);
        assert_eq!(achievement.global_unlock_rate, Field::Unavailable);
        assert_eq!(achievement.score, Field::Unsupported);
        assert_eq!(achievement.trophy_grade, Field::Unsupported);
        assert_eq!(achievement.display_order, Field::Available(3));
        assert!(!achievement.removed);
    }

    #[test]
    fn stored_scores_come_back_when_supported() {
        let kind: ScoreKind = "retroachievements:points".parse().unwrap();
        let mut stored = record();
        stored.score = Some(Score::new(kind.clone(), 10));
        let support = FieldSupport {
            achievement_points: true,
            ..FieldSupport::default()
        };
        assert_eq!(
            Achievement::resolve(stored, &support).score,
            Field::Available(Score::new(kind, 10))
        );
    }

    #[test]
    fn unlock_times_follow_the_capability() {
        let unlock = UnlockRecord {
            achievement_id: AchievementId::new(),
            variant: UnlockVariant::Standard,
            unlocked_at: None,
        };
        let with_times = FieldSupport {
            unlock_timestamps: true,
            ..FieldSupport::default()
        };
        assert_eq!(
            Unlock::resolve(unlock, &with_times).unlocked_at,
            Field::Unavailable
        );
        assert_eq!(
            Unlock::resolve(unlock, &FieldSupport::default()).unlocked_at,
            Field::Unsupported
        );
    }
}
