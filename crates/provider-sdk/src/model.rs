//! Data exchanged between the core and provider adapters.
//!
//! Adapters return these provider DTOs, never domain entities or database rows. Every optional
//! value is a [`Field`]: `Available`, `Unavailable` (supported, but no value for this item) or
//! `Unsupported` (the provider never supplies it). Adapters never return `NotSynced`: that state
//! only exists in storage.

use std::collections::BTreeMap;
use std::fmt;

use ah_domain::{
    AchievementCategory, Field, Percentage, ProviderId, Score, TrophyGrade, UnlockVariant,
};
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use url::Url;

macro_rules! non_empty_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Creates the identifier. Leading and trailing whitespace is not allowed.
            pub fn new(value: impl Into<String>) -> Result<Self, EmptyIdentifier> {
                let value = value.into();
                if value.is_empty() || value.trim() != value {
                    Err(EmptyIdentifier(stringify!($name)))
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
            type Error = EmptyIdentifier;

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

non_empty_id!(
    /// The account's identifier on the provider (for example a SteamID64 or a RetroAchievements
    /// ULID). Stable across renames whenever the provider offers such an identifier.
    ExternalAccountId
);
non_empty_id!(
    /// A game's identifier on the provider (for example a Steam app ID).
    ProviderGameId
);
non_empty_id!(
    /// An achievement's identifier on the provider (for example a Steam API name).
    ProviderAchievementId
);

/// Error for an empty or padded provider identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0} must be a non-empty identifier without surrounding whitespace")]
pub struct EmptyIdentifier(&'static str);

// --- Account linking -----------------------------------------------------------------------

/// Starts linking an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRequest {
    /// Where the provider should send the user back (OpenID `return_to`, OAuth `redirect_uri`).
    pub callback_url: Url,
    /// Opaque anti-forgery value, checked again when linking completes.
    pub state: String,
}

/// What the user has to do to link an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkChallenge {
    /// Send the browser to the provider (OpenID, OAuth).
    Redirect { url: Url },
    /// Ask the user for input, such as a public username.
    Input { fields: Vec<LinkField> },
}

/// One input the user provides to link an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkField {
    pub name: String,
    pub label: String,
    /// Secret inputs (API keys) are write-only: never echoed or logged.
    pub secret: bool,
    pub required: bool,
}

/// How linking completes.
#[derive(Debug)]
pub enum LinkResponse {
    /// The provider redirected back with these query parameters.
    Callback { query: Vec<(String, String)> },
    /// The user submitted the requested fields.
    Input {
        values: BTreeMap<String, SecretString>,
    },
}

/// How strongly a link proves that the user owns the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    /// The provider authenticated the user (OpenID, OAuth).
    Verified,
    /// The user named a public profile; only public data is read.
    PublicProfile,
}

/// An account the user linked.
#[derive(Debug)]
pub struct LinkedAccount {
    pub external_id: ExternalAccountId,
    pub display_name: Field<String>,
    pub avatar_url: Field<Url>,
    pub profile_url: Field<Url>,
    pub ownership: Ownership,
    /// Credential to store encrypted (refresh token, user API key), if the method needs one.
    pub credential: Option<SecretString>,
}

/// The account an adapter acts for, with decrypted credentials valid for this call only.
#[derive(Debug)]
pub struct AccountContext {
    pub provider: ProviderId,
    pub external_id: ExternalAccountId,
    pub credential: Option<SecretString>,
    /// Preferred language for names and descriptions, as a BCP 47 tag (for example "en").
    pub locale: Option<String>,
}

// --- Profile and library ---------------------------------------------------------------------

/// The account's profile on the provider.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderProfile {
    pub external_id: ExternalAccountId,
    pub display_name: String,
    pub avatar_url: Field<Url>,
    pub profile_url: Field<Url>,
    /// Account-wide totals the provider reports, one per metric kind.
    pub score_totals: Vec<Score>,
}

/// Reference to a game on the provider.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProviderGameRef {
    pub provider_game_id: ProviderGameId,
}

/// A game in the account's library.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderGameSummary {
    pub game: ProviderGameRef,
    pub title: String,
    /// Platform as the provider names it (for example "PC" or "Game Boy Advance").
    pub platform: Field<String>,
    pub icon_url: Field<Url>,
    pub cover_url: Field<Url>,
    pub playtime_minutes: Field<u64>,
    pub last_played_at: Field<DateTime<Utc>>,
    /// Achievement counts, when the library endpoint reports them.
    pub achievements_total: Field<u32>,
    pub achievements_unlocked: Field<u32>,
}

// --- Achievements ----------------------------------------------------------------------------

/// Definition of one achievement or trophy.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderAchievement {
    pub id: ProviderAchievementId,
    pub name: Field<String>,
    /// `Unavailable` when the provider withholds it (for example for hidden achievements).
    pub description: Field<String>,
    pub icon_url: Field<Url>,
    pub locked_icon_url: Field<Url>,
    pub is_secret: Field<bool>,
    pub score: Field<Score>,
    pub trophy_grade: Field<TrophyGrade>,
    pub category: Field<AchievementCategory>,
    pub global_unlock_rate: Field<Percentage>,
    pub display_order: Field<u32>,
    /// Adapter-specific extras. Namespaced and never interpreted by the core.
    pub metadata: serde_json::Value,
}

/// One unlock of one achievement by the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderUnlock {
    pub achievement: ProviderAchievementId,
    pub variant: UnlockVariant,
    /// `Unavailable` when the provider knows the achievement is unlocked but not when.
    pub unlocked_at: Field<DateTime<Utc>>,
}

/// Achievement definitions and the account's unlocks for one game, fetched together.
#[derive(Debug, Clone, PartialEq)]
pub struct GameAchievementsSnapshot {
    pub game: ProviderGameRef,
    pub achievements: Vec<ProviderAchievement>,
    /// Unlocked achievements only. "Locked" is everything in `achievements` without an unlock.
    pub unlocks: Vec<ProviderUnlock>,
}

/// An unlock from the provider's recent-unlocks feed (incremental sync).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderUnlockEvent {
    pub game: ProviderGameRef,
    pub unlock: ProviderUnlock,
}

// --- Health ----------------------------------------------------------------------------------

/// Result of an adapter's cheap reachability check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderHealthStatus {
    Operational,
    Degraded,
    Down,
}

/// Health reported by an adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderHealth {
    pub status: ProviderHealthStatus,
    /// Sanitized detail, safe to show to users.
    pub detail: Option<String>,
    pub checked_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_must_be_non_empty_and_trimmed() {
        assert_eq!(ProviderGameId::new("2552430").unwrap().as_str(), "2552430");
        assert!(ProviderGameId::new("").is_err());
        assert!(ExternalAccountId::new(" 7656119 ").is_err());
        assert_eq!(
            ProviderAchievementId::new("").unwrap_err().to_string(),
            "ProviderAchievementId must be a non-empty identifier without surrounding whitespace"
        );
    }

    #[test]
    fn identifiers_validate_when_deserialized() {
        assert!(serde_json::from_str::<ExternalAccountId>("\"\"").is_err());
        let id: ExternalAccountId = serde_json::from_str("\"76561197960287930\"").unwrap();
        assert_eq!(id.to_string(), "76561197960287930");
    }
}
