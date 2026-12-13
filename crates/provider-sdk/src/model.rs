//! Data exchanged between the core and provider adapters.
//!
//! Adapters return these provider DTOs, never domain entities or database rows. Every optional
//! value is a [`Field`]: `Available`, `Unavailable` (supported, but no value for this item) or
//! `Unsupported` (the provider never supplies it). Adapters never return `NotSynced`: that state
//! only exists in storage.

use std::collections::BTreeMap;
use std::sync::Arc;

pub use ah_domain::{
    AccountOwnership, ExternalAccountId, ExternalAchievementId, ExternalGameId, InvalidExternalId,
};
use ah_domain::{
    AchievementCategory, CompletionAward, Field, Percentage, ProviderId, Score, TrophyGrade,
    UnlockVariant,
};
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::budget::{RequestBudget, Unlimited};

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
    /// Key of the value in [`LinkResponse::Input`]: lowercase letters, digits and `_`.
    pub name: String,
    pub label: String,
    /// One sentence shown under the input, for example where to find a key.
    pub description: Option<String>,
    /// Secret inputs (API keys) are write-only: never echoed or logged, and stored only
    /// encrypted.
    pub secret: bool,
    pub required: bool,
}

impl LinkField {
    /// A required, visible input such as a username.
    pub fn text(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            description: None,
            secret: false,
            required: true,
        }
    }

    /// A required, write-only input such as an API key.
    pub fn secret(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            secret: true,
            ..Self::text(name, label)
        }
    }

    /// Makes the input optional.
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// How linking completes.
#[derive(Debug)]
pub enum LinkResponse {
    /// The provider redirected back with these query parameters. `request` is the request that
    /// started linking, kept by the core: the adapter checks that the callback answers it (same
    /// callback URL and state), so a response meant for another request is rejected.
    Callback {
        request: LinkRequest,
        query: Vec<(String, String)>,
    },
    /// The user submitted the requested fields.
    Input {
        values: BTreeMap<String, SecretString>,
    },
}

/// An account the user linked.
#[derive(Debug)]
pub struct LinkedAccount {
    pub external_id: ExternalAccountId,
    pub display_name: Field<String>,
    pub avatar_url: Field<Url>,
    pub profile_url: Field<Url>,
    pub ownership: AccountOwnership,
    /// Credential to store encrypted (refresh token, user API key), if the method needs one.
    pub credential: Option<SecretString>,
}

/// The account an adapter acts for, with decrypted credentials valid for this call only.
pub struct AccountContext {
    pub provider: ProviderId,
    pub external_id: ExternalAccountId,
    pub credential: Option<SecretString>,
    /// Preferred language for names and descriptions, as a BCP 47 tag (for example "en").
    pub locale: Option<String>,
    /// Adapters acquire one unit before every request they send for this account.
    pub budget: Arc<dyn RequestBudget>,
}

impl AccountContext {
    /// A context without credential, locale or request limit.
    pub fn new(provider: ProviderId, external_id: ExternalAccountId) -> Self {
        Self {
            provider,
            external_id,
            credential: None,
            locale: None,
            budget: Arc::new(Unlimited),
        }
    }

    #[must_use]
    pub fn with_credential(mut self, credential: Option<SecretString>) -> Self {
        self.credential = credential;
        self
    }

    #[must_use]
    pub fn with_locale(mut self, locale: Option<String>) -> Self {
        self.locale = locale;
        self
    }

    #[must_use]
    pub fn with_budget(mut self, budget: Arc<dyn RequestBudget>) -> Self {
        self.budget = budget;
        self
    }
}

impl std::fmt::Debug for AccountContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountContext")
            .field("provider", &self.provider)
            .field("external_id", &self.external_id)
            .field(
                "credential",
                &self.credential.as_ref().map(|_| "[REDACTED]"),
            )
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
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
    pub external_id: ExternalGameId,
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
    /// The highest award the player holds for the game (`Unavailable`: none yet). `Unsupported`
    /// without the CompletionAwards capability.
    pub completion_award: Field<CompletionAward>,
}

// --- Achievements ----------------------------------------------------------------------------

/// Definition of one achievement or trophy.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderAchievement {
    pub id: ExternalAchievementId,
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
    pub achievement: ExternalAchievementId,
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
    /// Playtime, for providers that report it per game rather than in the library
    /// (RetroAchievements). `Unsupported` otherwise; the core keeps the library's value then.
    pub playtime_minutes: Field<u64>,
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
