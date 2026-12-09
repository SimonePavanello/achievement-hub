//! A validated percentage in the range 0 to 100.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A finite value between 0 and 100 inclusive, such as a global unlock rate.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Percentage(f64);

impl Percentage {
    /// Creates a percentage, rejecting values outside 0..=100 and non-finite values.
    pub fn new(value: f64) -> Result<Self, InvalidPercentage> {
        if value.is_finite() && (0.0..=100.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidPercentage(value))
        }
    }

    /// Computes `part / whole` as a percentage. Returns `None` when `whole` is zero.
    pub fn from_ratio(part: u64, whole: u64) -> Option<Self> {
        if whole == 0 || part > whole {
            return None;
        }
        // u64 -> f64 can lose precision only above 2^53, far beyond achievement counts.
        Some(Self(part as f64 * 100.0 / whole as f64))
    }

    /// The value, between 0 and 100.
    pub fn value(self) -> f64 {
        self.0
    }
}

impl fmt::Display for Percentage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}%", self.0)
    }
}

impl TryFrom<f64> for Percentage {
    type Error = InvalidPercentage;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Percentage> for f64 {
    fn from(percentage: Percentage) -> Self {
        percentage.0
    }
}

/// Error returned for a value that is not a valid [`Percentage`].
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("{0} is not a percentage between 0 and 100")]
pub struct InvalidPercentage(pub f64);

#[cfg(test)]
mod tests {
    use super::Percentage;

    #[test]
    fn accepts_the_closed_range() {
        assert_eq!(Percentage::new(0.0).unwrap().value(), 0.0);
        assert_eq!(Percentage::new(42.5).unwrap().value(), 42.5);
        assert_eq!(Percentage::new(100.0).unwrap().value(), 100.0);
    }

    #[test]
    fn rejects_out_of_range_and_non_finite_values() {
        for value in [-0.1, 100.01, f64::NAN, f64::INFINITY] {
            assert!(
                Percentage::new(value).is_err(),
                "{value} should be rejected"
            );
        }
    }

    #[test]
    fn computes_ratios() {
        assert_eq!(Percentage::from_ratio(1, 4).unwrap().value(), 25.0);
        assert_eq!(Percentage::from_ratio(0, 0), None);
        assert_eq!(Percentage::from_ratio(5, 4), None);
    }

    #[test]
    fn round_trips_through_json_and_validates() {
        let json = serde_json::to_string(&Percentage::new(12.5).unwrap()).unwrap();
        assert_eq!(json, "12.5");
        assert!(serde_json::from_str::<Percentage>("120.0").is_err());
    }
}
