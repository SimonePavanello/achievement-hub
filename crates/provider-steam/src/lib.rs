//! Steam adapter for AchievementHub.
//!
//! Uses only official, documented interfaces, under the Steam Web API Terms of Use:
//!
//! * the **Steam Web API** for profiles, libraries and achievements, with the instance
//!   operator's own key (`STEAM_WEB_API_KEY`);
//! * **Steam OpenID 2.0** to link accounts: the user signs in on Steam, and no Steam password or
//!   secret is ever seen or stored.
//!
//! The adapter does not throttle: the sync engine applies the descriptor's rate limit.

mod api;
mod dto;
mod mapping;
mod openid;

use ah_domain::{AccountOwnership, Field, ProviderId};
use ah_provider_sdk::model::{
    AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkRequest, LinkResponse,
    LinkedAccount, ProviderGameRef, ProviderGameSummary, ProviderHealth, ProviderHealthStatus,
    ProviderProfile,
};
use ah_provider_sdk::{
    AuthMethod, Capability, GamingProvider, IntegrationStatus, ProviderDescriptor, ProviderError,
    RateLimitPolicy, Unlimited,
};
use async_trait::async_trait;
use chrono::Utc;
use secrecy::SecretString;
use url::Url;

use crate::api::{PlayerAchievements, SteamApi};
use crate::openid::OpenId;
pub use crate::openid::STEAM_OPENID_ENDPOINT;

/// Provider ID of Steam.
pub const PROVIDER_ID: &str = "steam";
/// Instance setting holding the operator's Steam Web API key.
pub const API_KEY_SETTING: &str = "STEAM_WEB_API_KEY";
/// Base URL of the Steam Web API.
pub const STEAM_WEB_API_URL: &str = "https://api.steampowered.com/";

/// What the Steam integration supports. Mirrors `docs/PROVIDER_INTEGRATION.md`.
pub fn descriptor() -> ProviderDescriptor {
    ProviderDescriptor::new(
        ProviderId::new(PROVIDER_ID).expect("the Steam provider ID is valid"),
        "Steam",
        IntegrationStatus::Available,
        "Official Steam Web API. Library and achievement data require public game details on \
         the Steam profile.",
    )
    .with_auth_methods([AuthMethod::OpenId2])
    .with_capabilities([
        Capability::Profile,
        Capability::Library,
        Capability::Playtime,
        Capability::AchievementSchema,
        Capability::AchievementProgress,
        Capability::UnlockTimestamps,
        Capability::HiddenAchievements,
        Capability::GlobalRarity,
    ])
    .with_rate_limit(RateLimitPolicy::per_second(1).with_daily_cap(100_000))
    .with_documentation_url("https://partner.steamgames.com/doc/webapi_overview")
    .with_terms_url("https://steamcommunity.com/dev/apiterms")
    .with_roadmap("Milestone 3")
    .with_secret_setting(
        API_KEY_SETTING,
        "Steam Web API key of this instance, registered at https://steamcommunity.com/dev/apikey \
         under the Steam Web API Terms of Use.",
    )
}

/// Where the adapter connects. Tests point both URLs at a local server.
#[derive(Debug, Clone)]
pub struct SteamConfig {
    /// The operator's key. Without it, data calls fail with `NotConfigured`.
    pub api_key: Option<SecretString>,
    pub web_api_url: Url,
    pub openid_endpoint: Url,
}

impl SteamConfig {
    /// The real Steam endpoints with the given key.
    pub fn new(api_key: Option<SecretString>) -> Self {
        Self {
            api_key,
            web_api_url: Url::parse(STEAM_WEB_API_URL).expect("valid Steam Web API URL"),
            openid_endpoint: Url::parse(STEAM_OPENID_ENDPOINT).expect("valid Steam OpenID URL"),
        }
    }
}

/// Steam language name for a BCP 47 tag (`l` parameter). Unknown languages fall back to English.
fn steam_language(locale: Option<&str>) -> &'static str {
    let locale = locale.unwrap_or("en").to_ascii_lowercase();
    let (language, region) = locale
        .split_once(['-', '_'])
        .unwrap_or((locale.as_str(), ""));
    match (language, region) {
        ("pt", "br") => "brazilian",
        ("zh", "tw" | "hk" | "hant") => "tchinese",
        ("zh", _) => "schinese",
        ("es", "419" | "mx" | "ar" | "co" | "cl") => "latam",
        ("it", _) => "italian",
        ("de", _) => "german",
        ("fr", _) => "french",
        ("es", _) => "spanish",
        ("pt", _) => "portuguese",
        ("ru", _) => "russian",
        ("ja", _) => "japanese",
        ("ko", _) => "koreana",
        ("pl", _) => "polish",
        ("nl", _) => "dutch",
        ("sv", _) => "swedish",
        ("da", _) => "danish",
        ("fi", _) => "finnish",
        ("nb" | "no", _) => "norwegian",
        ("tr", _) => "turkish",
        ("uk", _) => "ukrainian",
        ("cs", _) => "czech",
        ("hu", _) => "hungarian",
        ("ro", _) => "romanian",
        ("el", _) => "greek",
        ("th", _) => "thai",
        ("vi", _) => "vietnamese",
        ("bg", _) => "bulgarian",
        _ => "english",
    }
}

/// The Steam [`GamingProvider`].
pub struct SteamProvider {
    descriptor: ProviderDescriptor,
    http: reqwest::Client,
    api: SteamApi,
    openid: OpenId,
}

impl SteamProvider {
    /// `http` should be the shared outbound client (timeouts, user agent, https only).
    pub fn new(http: reqwest::Client, config: SteamConfig) -> Self {
        Self {
            descriptor: descriptor(),
            api: SteamApi::new(http.clone(), config.web_api_url, config.api_key),
            openid: OpenId::new(config.openid_endpoint),
            http,
        }
    }
}

impl std::fmt::Debug for SteamProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SteamProvider")
            .field("api_key_configured", &self.api.has_key())
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl GamingProvider for SteamProvider {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.descriptor
    }

    async fn health_check(&self) -> ProviderHealth {
        let (status, detail) = match self.api.server_info(&Unlimited).await {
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

    async fn begin_link(&self, request: LinkRequest) -> Result<LinkChallenge, ProviderError> {
        Ok(LinkChallenge::Redirect {
            url: self.openid.authorization_url(&request)?,
        })
    }

    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError> {
        let LinkResponse::Callback { request, query } = response else {
            return Err(ProviderError::InvalidResponse {
                reason: "Steam accounts are linked by signing in on Steam, not with a form".into(),
            });
        };
        let steam_id = self.openid.verify(&self.http, &request, &query).await?;

        // Name and avatar are a convenience: linking succeeds without them.
        let summary = if self.api.has_key() {
            match self.api.player_summary(&steam_id, &Unlimited).await {
                Ok(summary) => summary,
                Err(error) => {
                    tracing::warn!(error = %error, "could not read the Steam profile after linking");
                    None
                }
            }
        } else {
            None
        };
        let profile = summary.map(mapping::profile).transpose()?;

        Ok(LinkedAccount {
            external_id: mapping::account_id(&steam_id)?,
            display_name: profile.as_ref().map_or(Field::Unavailable, |profile| {
                Field::Available(profile.display_name.clone())
            }),
            avatar_url: profile
                .as_ref()
                .map_or(Field::Unavailable, |profile| profile.avatar_url.clone()),
            profile_url: profile
                .as_ref()
                .map_or(Field::Unavailable, |profile| profile.profile_url.clone()),
            ownership: AccountOwnership::Verified,
            credential: None,
        })
    }

    async fn fetch_profile(
        &self,
        account: &AccountContext,
    ) -> Result<ProviderProfile, ProviderError> {
        let summary = self
            .api
            .player_summary(account.external_id.as_str(), account.budget.as_ref())
            .await?
            .ok_or(ProviderError::NotFound)?;
        mapping::profile(summary)
    }

    async fn fetch_library(
        &self,
        account: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
        mapping::library(
            self.api
                .owned_games(account.external_id.as_str(), account.budget.as_ref())
                .await?,
        )
    }

    async fn fetch_game_achievements(
        &self,
        account: &AccountContext,
        game: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError> {
        let app_id = game.external_id.as_str();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ProviderError::NotFound);
        }
        let language = steam_language(account.locale.as_deref());

        // Unlocks first: for games without stats, the schema and rarity calls are skipped.
        let player = match self
            .api
            .player_achievements(
                account.external_id.as_str(),
                app_id,
                language,
                account.budget.as_ref(),
            )
            .await?
        {
            PlayerAchievements::NoStats => {
                return Ok(GameAchievementsSnapshot {
                    game: game.clone(),
                    achievements: Vec::new(),
                    unlocks: Vec::new(),
                    playtime_minutes: Field::Unsupported,
                });
            }
            PlayerAchievements::Achievements(list) => list,
        };
        let budget = account.budget.as_ref();
        let schema = self.api.schema(app_id, language, budget).await?;
        let rates = self.api.global_percentages(app_id, budget).await?;
        mapping::snapshot(game.clone(), schema, player, &rates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_locales_to_steam_languages() {
        assert_eq!(steam_language(None), "english");
        assert_eq!(steam_language(Some("it")), "italian");
        assert_eq!(steam_language(Some("pt-BR")), "brazilian");
        assert_eq!(steam_language(Some("zh-Hant")), "tchinese");
        assert_eq!(steam_language(Some("zh_CN")), "schinese");
        assert_eq!(steam_language(Some("xx")), "english");
    }

    #[test]
    fn the_descriptor_meets_the_contract() {
        let violations = ah_provider_sdk::contract::check_descriptor(&descriptor());
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn debug_output_never_shows_the_key() {
        let provider = SteamProvider::new(
            reqwest::Client::new(),
            SteamConfig::new(Some(SecretString::from("very-secret-key".to_owned()))),
        );
        let debug = format!("{provider:?}");
        assert!(debug.contains("api_key_configured: true"));
        assert!(!debug.contains("very-secret-key"));
    }
}
