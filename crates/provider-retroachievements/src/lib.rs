//! RetroAchievements adapter for AchievementHub.
//!
//! Uses only the official RetroAchievements Web API (<https://api-docs.retroachievements.org/>),
//! with a web API key: the instance operator's (`RA_WEB_API_KEY`), or a key the user gave for
//! their own account. Accounts are linked by username as **public profiles**: the adapter reads
//! public data and cannot prove that the profile belongs to the user.
//!
//! Users are addressed by their ULID, which never changes; usernames can.
//!
//! The adapter does not throttle: the sync engine applies the descriptor's rate limit.

mod api;
mod dto;
mod mapping;

use ah_domain::{AccountOwnership, Field, ProviderId, ScoreKind};
use ah_provider_sdk::model::{
    AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkField, LinkRequest, LinkResponse,
    LinkedAccount, ProviderGameRef, ProviderGameSummary, ProviderHealth, ProviderHealthStatus,
    ProviderProfile, ProviderUnlockEvent,
};
use ah_provider_sdk::{
    AuthMethod, Capability, GamingProvider, IntegrationStatus, ProviderDescriptor, ProviderError,
    RateLimitPolicy, RequestBudget, Unlimited,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::api::{Key, RetroApi};
use crate::mapping::Media;

/// Provider ID of RetroAchievements.
pub const PROVIDER_ID: &str = "retroachievements";
/// Instance setting holding the operator's web API key.
pub const API_KEY_SETTING: &str = "RA_WEB_API_KEY";
/// Base URL of the Web API.
pub const RA_API_URL: &str = "https://retroachievements.org/API/";
/// Host of badges, game icons and avatars (the API returns site-relative paths).
pub const RA_MEDIA_URL: &str = "https://media.retroachievements.org/";
/// The website, for profile links.
pub const RA_SITE_URL: &str = "https://retroachievements.org/";
/// Name of the link field holding the username (or ULID).
pub const USERNAME_FIELD: &str = "username";
/// Name of the optional link field holding the user's own web API key.
pub const API_KEY_FIELD: &str = "api_key";

/// Points of an achievement; account total: hardcore points.
pub const METRIC_POINTS: &str = "points";
/// Account total of points earned in softcore only.
pub const METRIC_SOFTCORE_POINTS: &str = "softcore-points";
/// RetroPoints: points weighted by rarity.
pub const METRIC_RETROPOINTS: &str = "retropoints";

/// Games per page of the completion progress (the API's maximum).
const PAGE_SIZE: u64 = 500;
/// Pages read at most: 25,000 games.
const MAX_PAGES: u64 = 50;
/// Recently played games read for their last play time (the API's maximum).
const RECENT_GAMES: u64 = 50;

fn provider_id() -> ProviderId {
    ProviderId::new(PROVIDER_ID).expect("the RetroAchievements provider ID is valid")
}

fn metric(name: &str) -> ScoreKind {
    ScoreKind::new(provider_id(), name).expect("the RetroAchievements metrics are valid")
}

/// What the RetroAchievements integration supports. Mirrors `docs/PROVIDER_INTEGRATION.md`.
pub fn descriptor() -> ProviderDescriptor {
    ProviderDescriptor::new(
        provider_id(),
        "RetroAchievements",
        IntegrationStatus::InDevelopment,
        "Official RetroAchievements Web API, including hardcore unlocks. Links a public profile \
         by username.",
    )
    .with_auth_methods([AuthMethod::PublicProfile])
    .with_link_field(
        LinkField::text(USERNAME_FIELD, "RetroAchievements username")
            .with_description("Your profile must be public; AchievementHub only reads it."),
    )
    .with_link_field(
        LinkField::secret(API_KEY_FIELD, "Your web API key")
            .optional()
            .with_description(
                "Lets requests for your account use your own key instead of this instance's. \
                 Find it under Keys in your RetroAchievements settings.",
            ),
    )
    .with_capabilities([
        Capability::Profile,
        Capability::Library,
        Capability::Playtime,
        Capability::AchievementSchema,
        Capability::AchievementProgress,
        Capability::UnlockTimestamps,
        Capability::AchievementPoints,
        Capability::GlobalRarity,
        Capability::HardcoreMode,
        Capability::CompletionAwards,
        Capability::RecentUnlocks,
    ])
    .with_metric(metric(METRIC_POINTS), "Points")
    .with_metric(metric(METRIC_SOFTCORE_POINTS), "Softcore points")
    .with_metric(metric(METRIC_RETROPOINTS), "RetroPoints")
    .with_rate_limit(RateLimitPolicy::per_second(1))
    .with_documentation_url("https://api-docs.retroachievements.org/")
    .with_roadmap("Milestone 4")
    .with_secret_setting(
        API_KEY_SETTING,
        "Web API key of a RetroAchievements account, from the Keys section of the control panel \
         at https://retroachievements.org/controlpanel.php.",
    )
}

/// Where the adapter connects. Tests point the URLs at a local server.
#[derive(Debug, Clone)]
pub struct RetroAchievementsConfig {
    /// The operator's key. Without it, only accounts with their own key can be read.
    pub api_key: Option<SecretString>,
    pub api_url: Url,
    pub media_url: Url,
    pub site_url: Url,
}

impl RetroAchievementsConfig {
    /// The real RetroAchievements endpoints with the given key.
    pub fn new(api_key: Option<SecretString>) -> Self {
        Self {
            api_key,
            api_url: Url::parse(RA_API_URL).expect("valid RetroAchievements API URL"),
            media_url: Url::parse(RA_MEDIA_URL).expect("valid RetroAchievements media URL"),
            site_url: Url::parse(RA_SITE_URL).expect("valid RetroAchievements site URL"),
        }
    }
}

/// A web API key as RetroAchievements issues it: letters and digits.
fn valid_key(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.chars().all(|char| char.is_ascii_alphanumeric())
}

/// A username or ULID as typed: letters, digits, `_`, `-` and `.`, up to 64 characters.
fn valid_user(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-' | '.'))
}

/// The RetroAchievements [`GamingProvider`].
pub struct RetroAchievementsProvider {
    descriptor: ProviderDescriptor,
    api: RetroApi,
    media: Media,
    api_key: Option<SecretString>,
}

impl RetroAchievementsProvider {
    /// `http` should be the shared outbound client (timeouts, user agent, https only).
    pub fn new(http: reqwest::Client, config: RetroAchievementsConfig) -> Self {
        Self {
            descriptor: descriptor(),
            api: RetroApi::new(http, config.api_url),
            media: Media {
                media_url: config.media_url,
                site_url: config.site_url,
            },
            api_key: config.api_key,
        }
    }

    fn instance_key(&self) -> Result<Key<'_>, ProviderError> {
        self.api_key
            .as_ref()
            .map(|key| Key {
                value: key.expose_secret(),
                own: false,
            })
            .ok_or_else(|| ProviderError::NotConfigured(format!("{API_KEY_SETTING} is not set")))
    }

    /// The account's own key when it has one, otherwise the instance's.
    fn key<'a>(&'a self, account: &'a AccountContext) -> Result<Key<'a>, ProviderError> {
        match &account.credential {
            Some(own) => Ok(Key {
                value: own.expose_secret(),
                own: true,
            }),
            None => self.instance_key(),
        }
    }

    async fn library_pages(
        &self,
        user: &str,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<dto::CompletionEntry>, ProviderError> {
        let mut entries = Vec::new();
        let mut offset = 0;
        for _ in 0..MAX_PAGES {
            let page = self
                .api
                .completion_progress(user, offset, PAGE_SIZE, key, budget)
                .await?;
            let read = page.results.len() as u64;
            entries.extend(page.results);
            offset += read;
            if read == 0 || offset >= page.total {
                return Ok(entries);
            }
        }
        tracing::warn!(
            games = entries.len(),
            "RetroAchievements library truncated at the page limit"
        );
        Ok(entries)
    }
}

impl std::fmt::Debug for RetroAchievementsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RetroAchievementsProvider")
            .field("api_key_configured", &self.api_key.is_some())
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl GamingProvider for RetroAchievementsProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn health_check(&self) -> ProviderHealth {
        let result = match self.instance_key() {
            Ok(key) => self.api.console_ids(key, &Unlimited).await,
            Err(error) => Err(error),
        };
        let (status, detail) = match result {
            Ok(()) => (ProviderHealthStatus::Operational, None),
            Err(error) if error.is_transient() => {
                (ProviderHealthStatus::Down, Some(error.to_string()))
            }
            Err(error) => (ProviderHealthStatus::Degraded, Some(error.to_string())),
        };
        ProviderHealth {
            status,
            detail,
            checked_at: Utc::now(),
        }
    }

    async fn begin_link(&self, _request: LinkRequest) -> Result<LinkChallenge, ProviderError> {
        Ok(LinkChallenge::Input {
            fields: self.descriptor.link_form.clone(),
        })
    }

    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError> {
        let LinkResponse::Input { values } = response else {
            return Err(ProviderError::InvalidResponse {
                reason: "RetroAchievements accounts are linked by username, not by a redirect"
                    .into(),
            });
        };
        let user = values
            .get(USERNAME_FIELD)
            .map(|value| value.expose_secret().trim().to_owned())
            .unwrap_or_default();
        if !valid_user(&user) {
            return Err(ProviderError::NotFound);
        }
        // The user's own key, if given, is checked by reading the profile with it.
        let own_key = values
            .get(API_KEY_FIELD)
            .map(|value| value.expose_secret().trim())
            .filter(|value| !value.is_empty());
        let key = match own_key {
            Some(value) if valid_key(value) => Key { value, own: true },
            Some(_) => return Err(ProviderError::Unauthorized),
            None => self.instance_key()?,
        };
        let profile = self.api.user_profile(&user, key, &Unlimited).await?;
        let linked = mapping::profile(&profile, &self.media)?;
        Ok(LinkedAccount {
            external_id: linked.external_id,
            display_name: Field::Available(linked.display_name),
            avatar_url: linked.avatar_url,
            profile_url: linked.profile_url,
            ownership: AccountOwnership::PublicProfile,
            credential: own_key.map(SecretString::from),
        })
    }

    async fn fetch_profile(
        &self,
        account: &AccountContext,
    ) -> Result<ProviderProfile, ProviderError> {
        let profile = self
            .api
            .user_profile(
                account.external_id.as_str(),
                self.key(account)?,
                account.budget.as_ref(),
            )
            .await?;
        let profile = mapping::profile(&profile, &self.media)?;
        if profile.external_id != account.external_id {
            return Err(ProviderError::InvalidResponse {
                reason: "RetroAchievements answered for another user".into(),
            });
        }
        Ok(profile)
    }

    async fn fetch_library(
        &self,
        account: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
        let user = account.external_id.as_str();
        let key = self.key(account)?;
        let budget = account.budget.as_ref();
        let entries = self.library_pages(user, key, budget).await?;
        let recent = self
            .api
            .recently_played(user, RECENT_GAMES, key, budget)
            .await?;
        mapping::library(entries, &recent, &self.media)
    }

    async fn fetch_game_achievements(
        &self,
        account: &AccountContext,
        game: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError> {
        let game_id = game.external_id.as_str();
        if game_id.is_empty() || !game_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ProviderError::NotFound);
        }
        let progress = self
            .api
            .game_progress(
                game_id,
                account.external_id.as_str(),
                self.key(account)?,
                account.budget.as_ref(),
            )
            .await?
            .ok_or(ProviderError::NotFound)?;
        mapping::snapshot(game.clone(), &progress, &self.media)
    }

    async fn fetch_unlocks_since(
        &self,
        account: &AccountContext,
        since: DateTime<Utc>,
    ) -> Result<Vec<ProviderUnlockEvent>, ProviderError> {
        let now = Utc::now();
        if since >= now {
            return Ok(Vec::new());
        }
        let earned = self
            .api
            .earned_between(
                account.external_id.as_str(),
                since.timestamp(),
                now.timestamp(),
                self.key(account)?,
                account.budget.as_ref(),
            )
            .await?;
        mapping::unlock_events(earned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_meets_the_contract() {
        let violations = ah_provider_sdk::contract::check_descriptor(&descriptor());
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn debug_output_never_shows_the_key() {
        let provider = RetroAchievementsProvider::new(
            reqwest::Client::new(),
            RetroAchievementsConfig::new(Some(SecretString::from("very-secret-key".to_owned()))),
        );
        let debug = format!("{provider:?}");
        assert!(debug.contains("api_key_configured: true"));
        assert!(!debug.contains("very-secret-key"));
    }

    #[test]
    fn accepts_usernames_and_ulids_only() {
        assert!(valid_user("SampleUser"));
        assert!(valid_user("00003EMFWR7XB8SDPEHB3K56ZQ"));
        assert!(!valid_user(""));
        assert!(!valid_user("name with spaces"));
        assert!(!valid_user("a/b"));
        assert!(!valid_user(&"x".repeat(65)));
    }
}
