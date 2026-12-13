//! Per-account, per-game progress.

use chrono::{DateTime, Utc};

use crate::catalog::FieldSupport;
use crate::field::Field;
use crate::ids::{GamingAccountId, ProviderGameId};
use crate::macros::string_enum;
use crate::percentage::Percentage;

string_enum! {
    /// A provider's award for finishing a game, from the lowest to the highest. Providers
    /// report the highest one a player holds (RetroAchievements does; Steam has none).
    pub enum AwardKind {
        /// Every achievement needed to beat the game, in softcore mode.
        BeatenSoftcore => "beaten_softcore",
        /// Every achievement needed to beat the game, in hardcore mode.
        BeatenHardcore => "beaten_hardcore",
        /// Every achievement, in softcore mode.
        Completed => "completed",
        /// Every achievement, in hardcore mode.
        Mastered => "mastered",
    }
}

/// The highest award a player holds for a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletionAward {
    pub kind: AwardKind,
    /// `None` when the provider does not say when it was granted.
    pub awarded_at: Option<DateTime<Utc>>,
}

/// Progress as stored and counted by the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameProgressRecord {
    pub gaming_account_id: GamingAccountId,
    pub provider_game_id: ProviderGameId,
    /// Achievements currently listed by the provider (removed ones excluded).
    pub achievements_total: u32,
    pub unlocked: u32,
    pub hardcore_unlocked: u32,
    pub playtime_minutes: Option<u64>,
    pub last_played_at: Option<DateTime<Utc>>,
    /// The highest award the player holds, if any.
    pub completion_award: Option<CompletionAward>,
    /// `None` until the game's achievements were synchronized for this account.
    pub synced_at: Option<DateTime<Utc>>,
}

/// Progress with explicit availability. Before the first sync every value is `NotSynced`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProgress {
    pub gaming_account_id: GamingAccountId,
    pub provider_game_id: ProviderGameId,
    pub synced_at: Option<DateTime<Utc>>,
    pub achievements_total: Field<u32>,
    pub unlocked: Field<u32>,
    pub hardcore_unlocked: Field<u32>,
    pub playtime_minutes: Field<u64>,
    pub last_played_at: Field<DateTime<Utc>>,
    /// `Unavailable` while the player holds no award for the game.
    pub completion_award: Field<CompletionAward>,
}

impl GameProgress {
    /// Rebuilds the domain view from stored progress.
    pub fn resolve(record: GameProgressRecord, support: &FieldSupport) -> Self {
        let synced = record.synced_at.is_some();
        let count = |value: u32| Field::resolve(true, synced, synced.then_some(value));
        Self {
            gaming_account_id: record.gaming_account_id,
            provider_game_id: record.provider_game_id,
            synced_at: record.synced_at,
            achievements_total: count(record.achievements_total),
            unlocked: count(record.unlocked),
            hardcore_unlocked: Field::resolve(
                support.hardcore_mode,
                synced,
                synced.then_some(record.hardcore_unlocked),
            ),
            playtime_minutes: Field::resolve(support.playtime, synced, record.playtime_minutes),
            last_played_at: Field::resolve(support.playtime, synced, record.last_played_at),
            completion_award: Field::resolve(
                support.completion_awards,
                synced,
                record.completion_award,
            ),
        }
    }

    /// Share of achievements unlocked. `Unavailable` for games without achievements.
    pub fn completion(&self) -> Field<Percentage> {
        ratio(&self.unlocked, &self.achievements_total)
    }

    /// Share of achievements unlocked in hardcore mode, where the provider supports it.
    pub fn hardcore_completion(&self) -> Field<Percentage> {
        ratio(&self.hardcore_unlocked, &self.achievements_total)
    }

    /// `true` once every achievement is unlocked (games without achievements never complete).
    pub fn is_complete(&self) -> bool {
        matches!(
            (&self.unlocked, &self.achievements_total),
            (Field::Available(unlocked), Field::Available(total)) if *total > 0 && unlocked >= total
        )
    }
}

fn ratio(part: &Field<u32>, whole: &Field<u32>) -> Field<Percentage> {
    match (part, whole) {
        (Field::Available(part), Field::Available(whole)) => {
            Field::from_option(Percentage::from_ratio(u64::from(*part), u64::from(*whole)))
        }
        (Field::Unsupported, _) | (_, Field::Unsupported) => Field::Unsupported,
        (Field::NotSynced, _) | (_, Field::NotSynced) => Field::NotSynced,
        _ => Field::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(total: u32, unlocked: u32, synced: bool) -> GameProgressRecord {
        GameProgressRecord {
            gaming_account_id: GamingAccountId::new(),
            provider_game_id: ProviderGameId::new(),
            achievements_total: total,
            unlocked,
            hardcore_unlocked: 1,
            playtime_minutes: Some(90),
            last_played_at: None,
            completion_award: None,
            synced_at: synced.then(Utc::now),
        }
    }

    #[test]
    fn unsynced_games_report_nothing() {
        let progress = GameProgress::resolve(record(0, 0, false), &FieldSupport::default());
        assert_eq!(progress.achievements_total, Field::NotSynced);
        assert_eq!(progress.unlocked, Field::NotSynced);
        assert_eq!(progress.completion(), Field::NotSynced);
        assert!(!progress.is_complete());
    }

    #[test]
    fn computes_completion_per_variant_where_supported() {
        let retro_like = FieldSupport {
            hardcore_mode: true,
            playtime: true,
            ..FieldSupport::default()
        };
        let progress = GameProgress::resolve(record(4, 2, true), &retro_like);
        assert_eq!(progress.completion().value().unwrap().value(), 50.0);
        assert_eq!(
            progress.hardcore_completion().value().unwrap().value(),
            25.0
        );
        assert_eq!(progress.playtime_minutes, Field::Available(90));
        assert_eq!(progress.last_played_at, Field::Unavailable);

        let steam_like = GameProgress::resolve(record(4, 2, true), &FieldSupport::default());
        assert_eq!(steam_like.hardcore_completion(), Field::Unsupported);
        assert_eq!(steam_like.playtime_minutes, Field::Unsupported);
    }

    #[test]
    fn games_without_achievements_have_no_completion() {
        let progress = GameProgress::resolve(record(0, 0, true), &FieldSupport::default());
        assert_eq!(progress.completion(), Field::Unavailable);
        assert!(!progress.is_complete());
    }

    #[test]
    fn reports_awards_where_the_provider_has_them() {
        let awards = FieldSupport {
            completion_awards: true,
            ..FieldSupport::default()
        };
        let mut mastered = record(3, 3, true);
        let award = CompletionAward {
            kind: AwardKind::Mastered,
            awarded_at: Some(Utc::now()),
        };
        mastered.completion_award = Some(award);
        assert_eq!(
            GameProgress::resolve(mastered, &awards).completion_award,
            Field::Available(award)
        );
        assert_eq!(
            GameProgress::resolve(record(3, 1, true), &awards).completion_award,
            Field::Unavailable,
            "no award yet"
        );
        assert_eq!(
            GameProgress::resolve(record(3, 1, false), &awards).completion_award,
            Field::NotSynced
        );
        assert_eq!(
            GameProgress::resolve(mastered, &FieldSupport::default()).completion_award,
            Field::Unsupported
        );
        assert_eq!(
            "beaten_hardcore".parse::<AwardKind>().unwrap(),
            AwardKind::BeatenHardcore
        );
    }

    #[test]
    fn detects_complete_games() {
        let progress = GameProgress::resolve(record(3, 3, true), &FieldSupport::default());
        assert!(progress.is_complete());
    }
}
