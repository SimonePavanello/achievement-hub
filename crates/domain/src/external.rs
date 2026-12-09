//! Identifiers that gaming providers assign (as opposed to AchievementHub's own IDs).

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! external_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Maximum length, in bytes. Provider identifiers are short; longer input is rejected.
            pub const MAX_LEN: usize = 256;

            /// Creates the identifier: non-empty, at most [`Self::MAX_LEN`] bytes, without
            /// surrounding whitespace.
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidExternalId> {
                let value = value.into();
                if value.is_empty() || value.len() > Self::MAX_LEN || value.trim() != value {
                    Err(InvalidExternalId(stringify!($name)))
                } else {
                    Ok(Self(value))
                }
            }

            /// The identifier as the provider spells it.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidExternalId;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    };
}

external_id!(
    /// The account's identifier on the provider (for example a SteamID64 or a RetroAchievements
    /// ULID). Stable across renames whenever the provider offers such an identifier.
    ExternalAccountId
);
external_id!(
    /// A game's identifier on the provider (for example a Steam app ID).
    ExternalGameId
);
external_id!(
    /// An achievement's identifier on the provider (for example a Steam API name).
    ExternalAchievementId
);

/// Error for an empty, padded or overly long provider identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0} must be a non-empty identifier of at most 256 bytes without surrounding whitespace")]
pub struct InvalidExternalId(&'static str);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_must_be_non_empty_trimmed_and_short() {
        assert_eq!(ExternalGameId::new("2552430").unwrap().as_str(), "2552430");
        assert!(ExternalGameId::new("").is_err());
        assert!(ExternalAccountId::new(" 7656119 ").is_err());
        assert!(ExternalAchievementId::new("a".repeat(257)).is_err());
        assert_eq!(
            ExternalAchievementId::new("").unwrap_err().to_string(),
            "ExternalAchievementId must be a non-empty identifier of at most 256 bytes without \
             surrounding whitespace"
        );
    }

    #[test]
    fn identifiers_validate_when_deserialized() {
        assert!(serde_json::from_str::<ExternalAccountId>("\"\"").is_err());
        let id: ExternalAccountId = serde_json::from_str("\"76561197960287930\"").unwrap();
        assert_eq!(id.to_string(), "76561197960287930");
    }
}
