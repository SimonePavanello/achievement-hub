//! Identity of gaming providers.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::slug::validate_slug;

/// Stable, URL-safe identifier of a gaming provider, such as `steam` or `retroachievements`.
///
/// Provider IDs appear in URLs, database keys, metric names and mapping files, so they are
/// restricted to lowercase ASCII letters, digits and single hyphens. The core never branches on a
/// specific value: providers are discovered through the registry, not hard-coded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProviderId(String);

impl ProviderId {
    /// Maximum length of a provider ID, in bytes.
    pub const MAX_LEN: usize = 32;

    /// Validates and creates a provider ID.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidProviderId> {
        let value = value.into();
        match validate_slug(&value, Self::MAX_LEN) {
            Ok(()) => Ok(Self(value)),
            Err(reason) => Err(InvalidProviderId { value, reason }),
        }
    }

    /// The ID as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ProviderId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for ProviderId {
    type Err = InvalidProviderId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl TryFrom<String> for ProviderId {
    type Error = InvalidProviderId;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ProviderId> for String {
    fn from(id: ProviderId) -> Self {
        id.0
    }
}

/// Error returned when a string is not a valid [`ProviderId`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid provider id {value:?}: {reason}")]
pub struct InvalidProviderId {
    value: String,
    reason: &'static str,
}

impl InvalidProviderId {
    /// Why the value was rejected.
    pub fn reason(&self) -> &'static str {
        self.reason
    }
}

#[cfg(test)]
mod tests {
    use super::ProviderId;

    #[test]
    fn accepts_provider_slugs() {
        let id = ProviderId::new("retroachievements").unwrap();
        assert_eq!(id.as_str(), "retroachievements");
        assert_eq!(id.to_string(), "retroachievements");
        assert_eq!(
            "xbox-network".parse::<ProviderId>().unwrap().as_str(),
            "xbox-network"
        );
    }

    #[test]
    fn rejects_invalid_values_with_a_reason() {
        let err = ProviderId::new("Steam").unwrap_err();
        assert_eq!(err.reason(), "must start with a lowercase ASCII letter");
        assert!(ProviderId::new("").is_err());
        assert!(ProviderId::new("a".repeat(ProviderId::MAX_LEN + 1)).is_err());
    }

    #[test]
    fn serializes_as_a_plain_string() {
        let id = ProviderId::new("steam").unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"steam\"");
        let back: ProviderId = serde_json::from_str("\"steam\"").unwrap();
        assert_eq!(back, id);
    }

    #[test]
    fn deserialization_validates() {
        assert!(serde_json::from_str::<ProviderId>("\"Not Valid\"").is_err());
    }
}
