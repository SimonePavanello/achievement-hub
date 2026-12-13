//! RetroAchievements Web API client: requests, response limits and error classification.
//!
//! Error messages are written here and never taken from `reqwest`: its errors include the request
//! URL, and RetroAchievements URLs carry the web API key in the query string (`y`).

use std::time::Duration;

use ah_provider_sdk::{ProviderError, RequestBudget};
use reqwest::{RequestBuilder, Response, StatusCode, header};
use serde::de::DeserializeOwned;
use url::Url;

use crate::API_KEY_SETTING;
use crate::dto::{
    CompletionProgress, EarnedAchievement, GameProgress, RecentlyPlayed, UserProfile,
};

/// Largest response body read. A full page of completion progress stays far below it.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// The web API key of a request, and whose it is.
#[derive(Clone, Copy)]
pub(crate) struct Key<'a> {
    pub value: &'a str,
    /// `true` for a key the user gave for their own account, `false` for the instance's key.
    pub own: bool,
}

/// A response that is not a success, kept so that each endpoint can interpret it.
#[derive(Debug)]
struct HttpFailure {
    status: StatusCode,
    retry_after: Option<Duration>,
}

async fn send(request: RequestBuilder) -> Result<Result<Vec<u8>, HttpFailure>, ProviderError> {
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
    if !status.is_success() {
        return Ok(Err(HttpFailure {
            status,
            retry_after,
        }));
    }

    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(ProviderError::InvalidResponse {
                reason: "the RetroAchievements response is larger than 16 MiB".into(),
            });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Ok(body))
}

fn transport_error(error: reqwest::Error) -> ProviderError {
    let reason = if error.is_timeout() {
        "RetroAchievements did not answer in time"
    } else if error.is_connect() {
        "RetroAchievements could not be reached"
    } else {
        "the request to RetroAchievements failed"
    };
    ProviderError::Unavailable {
        reason: reason.into(),
    }
}

/// The meaning of an HTTP failure on the web API.
fn classify(failure: &HttpFailure, key: Key<'_>) -> ProviderError {
    let status = failure.status;
    match status {
        StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited {
            retry_after: failure.retry_after,
        },
        // A rejected key: the user re-enters their own key, or the operator fixes the instance's.
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN if key.own => ProviderError::Unauthorized,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::NotConfigured(format!(
            "RetroAchievements rejected the request; check {API_KEY_SETTING}"
        )),
        // 422: the user identifier is not a valid username or ULID.
        StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => ProviderError::NotFound,
        _ if status.is_server_error() => ProviderError::Unavailable {
            reason: format!("RetroAchievements answered with HTTP {}", status.as_u16()),
        },
        _ => ProviderError::InvalidResponse {
            reason: format!("RetroAchievements answered with HTTP {}", status.as_u16()),
        },
    }
}

fn parse<T: DeserializeOwned>(body: &[u8], what: &str) -> Result<T, ProviderError> {
    serde_json::from_slice(body).map_err(|error| ProviderError::InvalidResponse {
        reason: format!("the {what} response could not be read: {error}"),
    })
}

/// `true` when the body is an empty JSON array: how several endpoints say "no such user or game".
fn is_empty_array(body: &[u8]) -> bool {
    serde_json::from_slice::<Vec<serde_json::Value>>(body).is_ok_and(|items| items.is_empty())
}

/// Web API endpoints used by the adapter.
pub(crate) struct RetroApi {
    http: reqwest::Client,
    base_url: Url,
}

impl RetroApi {
    pub(crate) fn new(http: reqwest::Client, base_url: Url) -> Self {
        Self { http, base_url }
    }

    async fn get(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<u8>, ProviderError> {
        budget.acquire().await?;
        let url = self.base_url.join(endpoint).map_err(|_| {
            ProviderError::NotConfigured("invalid RetroAchievements API base URL".into())
        })?;
        let request = self.http.get(url).query(params).query(&[("y", key.value)]);
        send(request)
            .await?
            .map_err(|failure| classify(&failure, key))
    }

    /// `API_GetUserProfile`: by username or ULID.
    pub(crate) async fn user_profile(
        &self,
        user: &str,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<UserProfile, ProviderError> {
        let body = self
            .get("API_GetUserProfile.php", &[("u", user)], key, budget)
            .await?;
        if is_empty_array(&body) {
            return Err(ProviderError::NotFound);
        }
        parse(&body, "user profile")
    }

    /// `API_GetUserCompletionProgress`: one page of the games the user has played, most recent
    /// unlock first.
    pub(crate) async fn completion_progress(
        &self,
        user: &str,
        offset: u64,
        count: u64,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<CompletionProgress, ProviderError> {
        let offset = offset.to_string();
        let count = count.to_string();
        let body = self
            .get(
                "API_GetUserCompletionProgress.php",
                &[("u", user), ("o", &offset), ("c", &count)],
                key,
                budget,
            )
            .await?;
        parse(&body, "completion progress")
    }

    /// `API_GetUserRecentlyPlayedGames`: up to `count` (at most 50) games, most recent first.
    pub(crate) async fn recently_played(
        &self,
        user: &str,
        count: u64,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<RecentlyPlayed>, ProviderError> {
        let count = count.to_string();
        let body = self
            .get(
                "API_GetUserRecentlyPlayedGames.php",
                &[("u", user), ("c", &count)],
                key,
                budget,
            )
            .await?;
        parse(&body, "recently played games")
    }

    /// `API_GetGameInfoAndUserProgress`: the game's achievements and the user's unlocks. `None`
    /// when the game or the user does not exist.
    pub(crate) async fn game_progress(
        &self,
        game_id: &str,
        user: &str,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<Option<GameProgress>, ProviderError> {
        let body = self
            .get(
                "API_GetGameInfoAndUserProgress.php",
                &[("g", game_id), ("u", user)],
                key,
                budget,
            )
            .await?;
        if is_empty_array(&body) {
            return Ok(None);
        }
        parse(&body, "game progress").map(Some)
    }

    /// `API_GetAchievementsEarnedBetween`: unlocks between two Unix times.
    pub(crate) async fn earned_between(
        &self,
        user: &str,
        from: i64,
        to: i64,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<Vec<EarnedAchievement>, ProviderError> {
        let from = from.to_string();
        let to = to.to_string();
        let body = self
            .get(
                "API_GetAchievementsEarnedBetween.php",
                &[("u", user), ("f", &from), ("t", &to)],
                key,
                budget,
            )
            .await?;
        parse(&body, "unlocks by date range")
    }

    /// `API_GetConsoleIDs`: a small list, used as the health check.
    pub(crate) async fn console_ids(
        &self,
        key: Key<'_>,
        budget: &dyn RequestBudget,
    ) -> Result<(), ProviderError> {
        let body = self
            .get(
                "API_GetConsoleIDs.php",
                &[("a", "1"), ("g", "1")],
                key,
                budget,
            )
            .await?;
        let consoles: Vec<serde_json::Value> = parse(&body, "console list")?;
        if consoles.is_empty() {
            return Err(ProviderError::InvalidResponse {
                reason: "the console list is empty".into(),
            });
        }
        Ok(())
    }
}
