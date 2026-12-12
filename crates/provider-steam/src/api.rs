//! Steam Web API client: requests, response limits and error classification.
//!
//! Error messages are written here and never taken from `reqwest`: its errors include the request
//! URL, and Steam URLs carry the API key in the query string.

use std::collections::HashMap;
use std::time::Duration;

use ah_provider_sdk::{ProviderError, RequestBudget};
use reqwest::{RequestBuilder, Response, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
use serde::de::DeserializeOwned;
use url::Url;

use crate::API_KEY_SETTING;
use crate::dto::{
    GlobalPercentagesEnvelope, OwnedGame, OwnedGamesEnvelope, PlayerAchievement,
    PlayerStatsEnvelope, PlayerSummariesEnvelope, PlayerSummary, SchemaAchievement, SchemaEnvelope,
};

/// Largest response body read. The largest libraries stay far below it.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// A response that is not a success, kept so that each endpoint can interpret it.
#[derive(Debug)]
pub(crate) struct HttpFailure {
    pub status: StatusCode,
    pub body: Vec<u8>,
    pub retry_after: Option<Duration>,
}

/// Sends a request and reads the body. Transport failures become `Unavailable`.
pub(crate) async fn send(
    request: RequestBuilder,
) -> Result<Result<Vec<u8>, HttpFailure>, ProviderError> {
    let response = request.send().await.map_err(transport_error)?;
    read(response).await
}

async fn read(mut response: Response) -> Result<Result<Vec<u8>, HttpFailure>, ProviderError> {
    let status = response.status();
    let retry_after = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_secs);

    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(ProviderError::InvalidResponse {
                reason: "the Steam response is larger than 16 MiB".into(),
            });
        }
        body.extend_from_slice(&chunk);
    }

    if status.is_success() {
        Ok(Ok(body))
    } else {
        Ok(Err(HttpFailure {
            status,
            body,
            retry_after,
        }))
    }
}

pub(crate) fn transport_error(error: reqwest::Error) -> ProviderError {
    let reason = if error.is_timeout() {
        "Steam did not answer in time"
    } else if error.is_connect() {
        "Steam could not be reached"
    } else {
        "the request to Steam failed"
    };
    ProviderError::Unavailable {
        reason: reason.into(),
    }
}

/// The usual meaning of an HTTP failure on the Steam Web API.
pub(crate) fn classify(failure: &HttpFailure) -> ProviderError {
    let status = failure.status;
    match status {
        StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited {
            retry_after: failure.retry_after,
        },
        // Steam answers 401 or 403 when the API key is invalid or revoked: the operator, not the
        // user, has to act.
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::NotConfigured(format!(
            "Steam rejected the request; check {API_KEY_SETTING}"
        )),
        StatusCode::NOT_FOUND => ProviderError::NotFound,
        _ if status.is_server_error() => ProviderError::Unavailable {
            reason: format!("Steam answered with HTTP {}", status.as_u16()),
        },
        _ => ProviderError::InvalidResponse {
            reason: format!("Steam answered with HTTP {}", status.as_u16()),
        },
    }
}

pub(crate) fn parse<T: DeserializeOwned>(body: &[u8], what: &str) -> Result<T, ProviderError> {
    serde_json::from_slice(body).map_err(|error| ProviderError::InvalidResponse {
        reason: format!("the {what} response could not be read: {error}"),
    })
}

/// The result of asking for a player's achievements in one game.
#[derive(Debug)]
pub(crate) enum PlayerAchievements {
    Achievements(Vec<PlayerAchievement>),
    /// The game has no stats or achievements: not an error.
    NoStats,
}

/// Steam Web API endpoints used by the adapter.
pub(crate) struct SteamApi {
    http: reqwest::Client,
    base_url: Url,
    key: Option<SecretString>,
}

impl SteamApi {
    pub(crate) fn new(http: reqwest::Client, base_url: Url, key: Option<SecretString>) -> Self {
        Self {
            http,
            base_url,
            key,
        }
    }

    pub(crate) fn has_key(&self) -> bool {
        self.key.is_some()
    }

    fn key(&self) -> Result<&str, ProviderError> {
        self.key
            .as_ref()
            .map(|key| key.expose_secret())
            .ok_or_else(|| ProviderError::NotConfigured(format!("{API_KEY_SETTING} is not set")))
    }

    async fn get(
        &self,
        path: &str,
        params: &[(&str, &str)],
        with_key: bool,
        budget: &dyn RequestBudget,
    ) -> Result<Result<Vec<u8>, HttpFailure>, ProviderError> {
        // The key check comes first: nothing is counted for a request that cannot be sent.
        if with_key {
            self.key()?;
        }
        budget.acquire().await?;
        let url = self
            .base_url
            .join(path)
            .map_err(|_| ProviderError::NotConfigured("invalid Steam Web API base URL".into()))?;
        let mut request = self
            .http
            .get(url)
            .query(&[("format", "json")])
            .query(params);
        if with_key {
            request = request.query(&[("key", self.key()?)]);
        }
        send(request).await
    }

    /// `ISteamUser/GetPlayerSummaries/v2`. `None` when Steam does not know the account.
    pub(crate) async fn player_summary(
        &self,
        steam_id: &str,
        budget: &dyn RequestBudget,
    ) -> Result<Option<PlayerSummary>, ProviderError> {
        let body = self
            .get(
                "ISteamUser/GetPlayerSummaries/v2/",
                &[("steamids", steam_id)],
                true,
                budget,
            )
            .await?
            .map_err(|failure| classify(&failure))?;
        let envelope: PlayerSummariesEnvelope = parse(&body, "player summary")?;
        Ok(envelope
            .response
            .players
            .into_iter()
            .find(|player| player.steamid == steam_id))
    }

    /// `IPlayerService/GetOwnedGames/v1`, with names and free games played.
    pub(crate) async fn owned_games(
        &self,
        steam_id: &str,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<OwnedGame>, ProviderError> {
        let body = self
            .get(
                "IPlayerService/GetOwnedGames/v1/",
                &[
                    ("steamid", steam_id),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
                ],
                true,
                budget,
            )
            .await?
            .map_err(|failure| classify(&failure))?;
        let envelope: OwnedGamesEnvelope = parse(&body, "owned games")?;
        // Steam answers an empty object when game details are private.
        if envelope.response.game_count.is_none() {
            return Err(ProviderError::PrivateProfile);
        }
        Ok(envelope.response.games)
    }

    /// `ISteamUserStats/GetSchemaForGame/v2`: achievement definitions in `language`.
    pub(crate) async fn schema(
        &self,
        app_id: &str,
        language: &str,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<SchemaAchievement>, ProviderError> {
        let body = match self
            .get(
                "ISteamUserStats/GetSchemaForGame/v2/",
                &[("appid", app_id), ("l", language)],
                true,
                budget,
            )
            .await?
        {
            Ok(body) => body,
            // Apps without a stats schema.
            Err(failure) if failure.status == StatusCode::BAD_REQUEST => return Ok(Vec::new()),
            Err(failure) => return Err(classify(&failure)),
        };
        let envelope: SchemaEnvelope = parse(&body, "achievement schema")?;
        Ok(envelope
            .game
            .available_game_stats
            .map(|stats| stats.achievements)
            .unwrap_or_default())
    }

    /// `ISteamUserStats/GetPlayerAchievements/v1`: unlock state and times.
    pub(crate) async fn player_achievements(
        &self,
        steam_id: &str,
        app_id: &str,
        language: &str,
        budget: &dyn RequestBudget,
    ) -> Result<PlayerAchievements, ProviderError> {
        let response = self
            .get(
                "ISteamUserStats/GetPlayerAchievements/v1/",
                &[("steamid", steam_id), ("appid", app_id), ("l", language)],
                true,
                budget,
            )
            .await?;
        let (body, failure) = match response {
            Ok(body) => (body, None),
            Err(failure) => (failure.body.clone(), Some(failure)),
        };

        // Errors come as `{"playerstats": {"error": "...", "success": false}}`, with 400 or 403.
        let parsed = parse::<PlayerStatsEnvelope>(&body, "player achievements");
        let error = parsed
            .as_ref()
            .ok()
            .and_then(|envelope| envelope.playerstats.error.as_deref())
            .map(str::to_ascii_lowercase);
        if let Some(error) = &error {
            if error.contains("not public") {
                return Err(ProviderError::PrivateProfile);
            }
            if error.contains("no stats") {
                return Ok(PlayerAchievements::NoStats);
            }
        }
        if let Some(failure) = failure {
            return Err(classify(&failure));
        }

        let envelope = parsed?;
        if envelope.playerstats.success == Some(false) {
            return Err(ProviderError::InvalidResponse {
                reason: "Steam reported a failure without an explanation".into(),
            });
        }
        Ok(PlayerAchievements::Achievements(
            envelope.playerstats.achievements.unwrap_or_default(),
        ))
    }

    /// `ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2`: share of players with each
    /// achievement. Empty when Steam has no figures for the app.
    pub(crate) async fn global_percentages(
        &self,
        app_id: &str,
        budget: &dyn RequestBudget,
    ) -> Result<HashMap<String, f64>, ProviderError> {
        let body = match self
            .get(
                "ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
                &[("gameid", app_id)],
                false,
                budget,
            )
            .await?
        {
            Ok(body) => body,
            Err(failure)
                if matches!(
                    failure.status,
                    StatusCode::BAD_REQUEST | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
                ) =>
            {
                return Ok(HashMap::new());
            }
            Err(failure) => return Err(classify(&failure)),
        };
        let envelope: GlobalPercentagesEnvelope = parse(&body, "global achievement percentages")?;
        Ok(envelope
            .achievementpercentages
            .unwrap_or_default()
            .achievements
            .into_iter()
            .filter_map(|entry| entry.percent.as_f64().map(|percent| (entry.name, percent)))
            .collect())
    }

    /// `ISteamWebAPIUtil/GetServerInfo/v1`: a cheap call that needs no key.
    pub(crate) async fn server_info(
        &self,
        budget: &dyn RequestBudget,
    ) -> Result<(), ProviderError> {
        let body = self
            .get("ISteamWebAPIUtil/GetServerInfo/v1/", &[], false, budget)
            .await?
            .map_err(|failure| classify(&failure))?;
        let value: serde_json::Value = parse(&body, "server info")?;
        if value.get("servertime").is_some() {
            Ok(())
        } else {
            Err(ProviderError::InvalidResponse {
                reason: "the server info response has no server time".into(),
            })
        }
    }
}
