//! Capability discovery: what kinds of data a provider can supply.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// One kind of data or behaviour a provider supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Display name, avatar and profile link of the linked account.
    Profile,
    /// The games owned or played by the account.
    Library,
    /// Time played per game.
    Playtime,
    /// Achievement definitions (names, descriptions, icons).
    AchievementSchema,
    /// Which achievements the account has unlocked.
    AchievementProgress,
    /// When each achievement was unlocked.
    UnlockTimestamps,
    /// Whether an achievement is secret or hidden until unlocked.
    HiddenAchievements,
    /// Share of players who unlocked an achievement.
    GlobalRarity,
    /// A provider-specific score per achievement (see `MetricDescriptor`).
    AchievementPoints,
    /// Trophy grades (bronze, silver, gold, platinum).
    TrophyGrades,
    /// Separate hardcore unlocks.
    HardcoreMode,
    /// Game-level awards such as "mastered" or "platinum".
    CompletionAwards,
    /// A feed of unlocks since a point in time, used for incremental sync.
    RecentUnlocks,
}

impl Capability {
    /// Every capability, in declaration order.
    pub const ALL: [Capability; 13] = [
        Capability::Profile,
        Capability::Library,
        Capability::Playtime,
        Capability::AchievementSchema,
        Capability::AchievementProgress,
        Capability::UnlockTimestamps,
        Capability::HiddenAchievements,
        Capability::GlobalRarity,
        Capability::AchievementPoints,
        Capability::TrophyGrades,
        Capability::HardcoreMode,
        Capability::CompletionAwards,
        Capability::RecentUnlocks,
    ];
}

/// A set of capabilities, kept in a stable order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilitySet(BTreeSet<Capability>);

impl CapabilitySet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the set with `capability` added.
    pub fn with(mut self, capability: Capability) -> Self {
        self.0.insert(capability);
        self
    }

    /// `true` if the provider supports `capability`.
    pub fn contains(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    /// Iterates in a stable order.
    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.0.iter().copied()
    }

    /// Number of capabilities.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// `true` if no capability is supported.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<Capability> for CapabilitySet {
    fn from_iter<I: IntoIterator<Item = Capability>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl<const N: usize> From<[Capability; N]> for CapabilitySet {
    fn from(capabilities: [Capability; N]) -> Self {
        capabilities.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Capability, CapabilitySet};

    #[test]
    fn behaves_as_a_set() {
        let set = CapabilitySet::from([
            Capability::Library,
            Capability::Profile,
            Capability::Library,
        ]);
        assert_eq!(set.len(), 2);
        assert!(set.contains(Capability::Profile));
        assert!(!set.contains(Capability::HardcoreMode));
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            vec![Capability::Profile, Capability::Library]
        );
    }

    #[test]
    fn serializes_as_a_list_of_names() {
        let set = CapabilitySet::new()
            .with(Capability::UnlockTimestamps)
            .with(Capability::Profile);
        assert_eq!(
            serde_json::to_string(&set).unwrap(),
            r#"["profile","unlock_timestamps"]"#
        );
    }

    #[test]
    fn all_lists_every_capability_once() {
        let set: CapabilitySet = Capability::ALL.into_iter().collect();
        assert_eq!(set.len(), Capability::ALL.len());
    }
}
