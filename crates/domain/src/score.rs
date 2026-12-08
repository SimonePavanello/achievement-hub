//! Provider-specific scoring metrics that are never compared or summed across kinds.
//!
//! Xbox Gamerscore, RetroAchievements points and RetroAchievements RetroPoints measure different
//! things on different scales. Adding them together would produce a meaningless number, so the
//! domain makes it impossible: every [`Score`] carries its [`ScoreKind`], addition is only defined
//! within one kind, and [`ScoreTotals`] keeps one total per kind with no "grand total".
//!
//! Cross-provider statistics use achievement counts and completion percentages instead, which
//! mean the same thing on every provider.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::provider::ProviderId;
use crate::slug::validate_slug;

/// Identifies one provider-specific metric, written as `<provider>:<metric>`,
/// for example `xbox:gamerscore` or `retroachievements:retropoints`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScoreKind {
    provider: ProviderId,
    metric: String,
}

impl ScoreKind {
    /// Maximum length of the metric part, in bytes.
    pub const MAX_METRIC_LEN: usize = 32;

    /// Creates a metric identifier for `provider`.
    pub fn new(provider: ProviderId, metric: impl Into<String>) -> Result<Self, InvalidScoreKind> {
        let metric = metric.into();
        if let Err(reason) = validate_slug(&metric, Self::MAX_METRIC_LEN) {
            return Err(InvalidScoreKind {
                value: format!("{provider}:{metric}"),
                reason,
            });
        }
        Ok(Self { provider, metric })
    }

    /// The provider that defines this metric.
    pub fn provider(&self) -> &ProviderId {
        &self.provider
    }

    /// The metric name within the provider.
    pub fn metric(&self) -> &str {
        &self.metric
    }
}

impl fmt::Display for ScoreKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider, self.metric)
    }
}

impl FromStr for ScoreKind {
    type Err = InvalidScoreKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let Some((provider, metric)) = value.split_once(':') else {
            return Err(InvalidScoreKind {
                value: value.to_owned(),
                reason: "must have the form <provider>:<metric>",
            });
        };
        let provider = ProviderId::new(provider).map_err(|err| InvalidScoreKind {
            value: value.to_owned(),
            reason: err.reason(),
        })?;
        Self::new(provider, metric)
    }
}

impl TryFrom<String> for ScoreKind {
    type Error = InvalidScoreKind;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<ScoreKind> for String {
    fn from(kind: ScoreKind) -> Self {
        kind.to_string()
    }
}

/// Error returned when a string is not a valid [`ScoreKind`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid score kind {value:?}: {reason}")]
pub struct InvalidScoreKind {
    value: String,
    reason: &'static str,
}

/// An amount of one specific metric.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Score {
    kind: ScoreKind,
    value: u64,
}

impl Score {
    /// Creates a score of the given kind.
    pub fn new(kind: ScoreKind, value: u64) -> Self {
        Self { kind, value }
    }

    /// The metric this score is expressed in.
    pub fn kind(&self) -> &ScoreKind {
        &self.kind
    }

    /// The amount.
    pub fn value(&self) -> u64 {
        self.value
    }

    /// Adds two scores of the same kind.
    ///
    /// Scores of different kinds are not comparable, so combining them is an error rather than a
    /// silent sum.
    pub fn checked_add(&self, other: &Score) -> Result<Score, ScoreError> {
        if self.kind != other.kind {
            return Err(ScoreError::IncompatibleKinds {
                left: self.kind.clone(),
                right: other.kind.clone(),
            });
        }
        let value = self
            .value
            .checked_add(other.value)
            .ok_or(ScoreError::Overflow)?;
        Ok(Score {
            kind: self.kind.clone(),
            value,
        })
    }
}

/// Errors when combining scores.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScoreError {
    /// The scores measure different metrics.
    #[error("cannot combine {left} with {right}: metrics of different kinds are not comparable")]
    IncompatibleKinds { left: ScoreKind, right: ScoreKind },
    /// The sum does not fit in a `u64`.
    #[error("score overflow")]
    Overflow,
}

/// Running totals, one per metric kind.
///
/// There is intentionally no method that collapses the totals into a single number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ScoreTotals(BTreeMap<ScoreKind, u64>);

impl ScoreTotals {
    /// Creates empty totals.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `score` to the total of its own kind (saturating).
    pub fn record(&mut self, score: &Score) {
        let total = self.0.entry(score.kind.clone()).or_insert(0);
        *total = total.saturating_add(score.value);
    }

    /// The total for one kind, or `None` if nothing of that kind was recorded.
    pub fn get(&self, kind: &ScoreKind) -> Option<u64> {
        self.0.get(kind).copied()
    }

    /// Iterates over `(kind, total)` pairs in a stable order.
    pub fn iter(&self) -> impl Iterator<Item = (&ScoreKind, u64)> {
        self.0.iter().map(|(kind, total)| (kind, *total))
    }

    /// Number of distinct kinds recorded.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if nothing was recorded.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'a> FromIterator<&'a Score> for ScoreTotals {
    fn from_iter<I: IntoIterator<Item = &'a Score>>(iter: I) -> Self {
        let mut totals = Self::new();
        for score in iter {
            totals.record(score);
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::{Score, ScoreError, ScoreKind, ScoreTotals};
    use crate::ProviderId;
    use serde_json::json;

    fn kind(value: &str) -> ScoreKind {
        value.parse().unwrap()
    }

    #[test]
    fn kind_round_trips_through_its_string_form() {
        let points =
            ScoreKind::new(ProviderId::new("retroachievements").unwrap(), "points").unwrap();
        assert_eq!(points.to_string(), "retroachievements:points");
        assert_eq!(kind("retroachievements:points"), points);
        assert_eq!(points.provider().as_str(), "retroachievements");
        assert_eq!(points.metric(), "points");
    }

    #[test]
    fn rejects_malformed_kinds() {
        for value in [
            "points",
            "steam:",
            ":points",
            "steam:Points",
            "Steam:points",
            "a:b:c",
        ] {
            assert!(
                value.parse::<ScoreKind>().is_err(),
                "{value:?} should be rejected"
            );
        }
    }

    #[test]
    fn adds_scores_of_the_same_kind() {
        let a = Score::new(kind("xbox:gamerscore"), 30);
        let b = Score::new(kind("xbox:gamerscore"), 70);
        assert_eq!(a.checked_add(&b).unwrap().value(), 100);
    }

    #[test]
    fn refuses_to_add_different_kinds() {
        let gamerscore = Score::new(kind("xbox:gamerscore"), 30);
        let ra_points = Score::new(kind("retroachievements:points"), 10);
        assert!(matches!(
            gamerscore.checked_add(&ra_points),
            Err(ScoreError::IncompatibleKinds { .. })
        ));
    }

    #[test]
    fn detects_overflow() {
        let a = Score::new(kind("xbox:gamerscore"), u64::MAX);
        let b = Score::new(kind("xbox:gamerscore"), 1);
        assert_eq!(a.checked_add(&b), Err(ScoreError::Overflow));
    }

    #[test]
    fn totals_keep_every_kind_separate() {
        let scores = [
            Score::new(kind("retroachievements:points"), 10),
            Score::new(kind("retroachievements:retropoints"), 42),
            Score::new(kind("retroachievements:points"), 5),
            Score::new(kind("xbox:gamerscore"), 100),
        ];
        let totals: ScoreTotals = scores.iter().collect();

        assert_eq!(totals.len(), 3);
        assert_eq!(totals.get(&kind("retroachievements:points")), Some(15));
        assert_eq!(totals.get(&kind("retroachievements:retropoints")), Some(42));
        assert_eq!(totals.get(&kind("xbox:gamerscore")), Some(100));
        assert_eq!(totals.get(&kind("steam:points")), None);
    }

    #[test]
    fn serializes_kinds_as_strings() {
        let score = Score::new(kind("xbox:gamerscore"), 10);
        assert_eq!(
            serde_json::to_value(&score).unwrap(),
            json!({ "kind": "xbox:gamerscore", "value": 10 })
        );

        let totals: ScoreTotals = [score].iter().collect();
        assert_eq!(
            serde_json::to_value(&totals).unwrap(),
            json!({ "xbox:gamerscore": 10 })
        );
    }
}
