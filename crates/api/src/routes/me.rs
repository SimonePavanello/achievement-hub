//! The signed-in user and their linked gaming accounts.
//!
//! * `GET    /api/v1/me`: the signed-in user.
//! * `GET    /api/v1/me/accounts`: their gaming accounts.
//! * `DELETE /api/v1/me/accounts/{id}`: unlinks one, with its synchronized data.
//! * `POST   /api/v1/me/accounts/{id}/sync`: queues a synchronization now ("sync now").
//! * `GET    /api/v1/me/accounts/{id}/sync-runs`: the account's latest synchronizations.
//! * `POST   /api/v1/me/accounts/link/{provider}`: starts linking; returns the provider's
//!   sign-in URL.
//! * `POST   /api/v1/me/accounts/link/{provider}/complete`: finishes linking with the query the
//!   provider sent back to `<AH_PUBLIC_URL>/accounts/link/{provider}/callback`.
//! * `POST   /api/v1/me/accounts/link/{provider}/form`: links an account of a provider linked with
//!   a form (its `setup.link_form` in the provider catalog), such as a public username.

use std::collections::BTreeMap;

use ah_application::domain::{GamingAccount, GamingAccountId, ProviderId, SyncRun};
use ah_application::persistence::SyncJob;
use ah_application::sync::AccountSync;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use validator::{Validate, ValidationError, ValidationErrors};

use crate::AppState;
use crate::extract::{Client, CurrentUser, ValidatedJson};
use crate::problem::ApiError;
use crate::routes::auth::UserDto;

/// A linked account on a gaming provider. Credentials are never returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GamingAccountDto {
    pub id: String,
    /// Provider ID, for example `steam`.
    pub provider: String,
    /// The account ID on the provider.
    pub external_id: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_url: Option<String>,
    /// `verified` (the provider authenticated the user) or `public_profile`.
    pub ownership: String,
    /// `active`, `needs_attention` or `disabled`.
    pub status: String,
    pub linked_at: DateTime<Utc>,
    /// `null` until the first successful synchronization.
    pub last_synced_at: Option<DateTime<Utc>>,
    /// Queued or running synchronization and the latest run. Only in the account list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync: Option<AccountSyncDto>,
}

/// A queued or running synchronization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SyncJobDto {
    /// `queued` or `running`.
    pub status: String,
    /// `manual` or `scheduled`.
    pub trigger: String,
    /// Not started before this time (retries wait with backoff).
    pub run_after: DateTime<Utc>,
    pub attempts: u32,
    /// Why the job waits for a retry, if it does.
    pub last_error: Option<String>,
}

impl From<&SyncJob> for SyncJobDto {
    fn from(job: &SyncJob) -> Self {
        Self {
            status: job.status.as_str().to_owned(),
            trigger: job.trigger.as_str().to_owned(),
            run_after: job.run_after,
            attempts: job.attempts,
            last_error: job.last_error.clone(),
        }
    }
}

/// One synchronization of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SyncRunDto {
    pub id: String,
    /// `manual` or `scheduled`.
    pub trigger: String,
    /// `full` or `incremental`.
    pub mode: String,
    /// `running`, `succeeded`, `partial`, `failed` or `cancelled`.
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub games_synced: u32,
    pub achievements_upserted: u32,
    pub unlocks_recorded: u32,
    /// Requests sent to the provider.
    pub api_calls: u32,
    /// For example `rate_limited`, `private_profile` or `game_errors`.
    pub error_kind: Option<String>,
    /// Sanitized explanation, safe to show.
    pub error_message: Option<String>,
}

impl From<&SyncRun> for SyncRunDto {
    fn from(run: &SyncRun) -> Self {
        Self {
            id: run.id.to_string(),
            trigger: run.trigger.as_str().to_owned(),
            mode: run.mode.as_str().to_owned(),
            status: run.status.as_str().to_owned(),
            started_at: run.started_at,
            finished_at: run.finished_at,
            games_synced: run.stats.games_synced,
            achievements_upserted: run.stats.achievements_upserted,
            unlocks_recorded: run.stats.unlocks_recorded,
            api_calls: run.stats.api_calls,
            error_kind: run.failure.as_ref().map(|failure| failure.kind.clone()),
            error_message: run.failure.as_ref().map(|failure| failure.message.clone()),
        }
    }
}

/// An account's synchronization state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountSyncDto {
    pub job: Option<SyncJobDto>,
    pub last_run: Option<SyncRunDto>,
}

impl From<&AccountSync> for AccountSyncDto {
    fn from(sync: &AccountSync) -> Self {
        Self {
            job: sync.job.as_ref().map(Into::into),
            last_run: sync.last_run.as_ref().map(Into::into),
        }
    }
}

/// An account's latest synchronizations, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SyncRunListResponse {
    pub runs: Vec<SyncRunDto>,
}

/// How many runs to list.
#[derive(Debug, Clone, Copy, Deserialize, IntoParams)]
pub struct SyncRunsQuery {
    /// 1 to 50, default 10.
    pub limit: Option<u32>,
}

impl From<&GamingAccount> for GamingAccountDto {
    fn from(account: &GamingAccount) -> Self {
        Self {
            id: account.id.to_string(),
            provider: account.provider.to_string(),
            external_id: account.external_id.as_str().to_owned(),
            display_name: account.display_name.clone(),
            avatar_url: account.avatar_url.clone(),
            profile_url: account.profile_url.clone(),
            ownership: account.ownership.as_str().to_owned(),
            status: account.status.as_str().to_owned(),
            linked_at: account.linked_at,
            last_synced_at: account.last_synced_at,
            sync: None,
        }
    }
}

/// The gaming accounts of the signed-in user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GamingAccountListResponse {
    pub accounts: Vec<GamingAccountDto>,
}

/// Where to send the browser to link an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkStartResponse {
    /// The provider's sign-in page. Valid for 10 minutes, once.
    pub redirect_url: String,
}

/// The provider's answer, as it arrived at the callback URL.
#[derive(Debug, Clone, Deserialize, Validate, ToSchema)]
pub struct CompleteLinkRequest {
    /// The callback's query string, without the leading `?`.
    #[validate(length(min = 1, max = 8192, message = "must contain 1 to 8192 characters"))]
    pub query: String,
}

/// The values of a provider's link form, by input name.
#[derive(Clone, Deserialize, ToSchema)]
pub struct FormLinkRequest {
    /// For example `{"username": "PlayerOne"}`. Empty values count as absent. Secret values
    /// (keys) are stored only encrypted and never returned.
    pub values: BTreeMap<String, String>,
}

/// Lists the input names only: values may be keys.
impl std::fmt::Debug for FormLinkRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormLinkRequest")
            .field("values", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Validate for FormLinkRequest {
    fn validate(&self) -> Result<(), ValidationErrors> {
        let message = if self.values.is_empty() || self.values.len() > 16 {
            Some("must contain 1 to 16 values")
        } else if self
            .values
            .iter()
            .any(|(name, value)| name.len() > 32 || value.len() > 512)
        {
            Some("names have at most 32 characters and values at most 512")
        } else {
            None
        };
        let mut errors = ValidationErrors::new();
        if let Some(message) = message {
            errors.add(
                "values",
                ValidationError::new("length").with_message(message.into()),
            );
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn provider_id(id: String) -> Result<ProviderId, ApiError> {
    ProviderId::new(id).map_err(|_| ApiError::not_found("No provider with this ID exists."))
}

/// Starts linking an account of `provider`.
#[utoipa::path(
    post,
    path = "/api/v1/me/accounts/link/{provider}",
    tag = "me",
    security(("session" = [])),
    params(("provider" = String, Path, description = "Provider ID, for example `steam`")),
    responses(
        (status = 200, description = "Send the browser to `redirect_url`", body = LinkStartResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "Unknown provider", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 409, description = "The provider cannot be linked on this instance",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn begin_link(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Path(provider): Path<String>,
) -> Result<Json<LinkStartResponse>, ApiError> {
    let url = state
        .linking
        .begin(&auth.user, &provider_id(provider)?, Utc::now())
        .await?;
    Ok(Json(LinkStartResponse {
        redirect_url: url.to_string(),
    }))
}

/// Finishes linking with the provider's answer. Links the account, or refreshes it when the
/// user had already linked it.
#[utoipa::path(
    post,
    path = "/api/v1/me/accounts/link/{provider}/complete",
    tag = "me",
    security(("session" = [])),
    params(("provider" = String, Path, description = "Provider ID, for example `steam`")),
    request_body = CompleteLinkRequest,
    responses(
        (status = 201, description = "Linked", body = GamingAccountDto),
        (status = 200, description = "Already linked; profile refreshed", body = GamingAccountDto),
        (status = 400, description = "Unknown, expired or used link request",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 403, description = "The provider did not confirm the account",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 503, description = "The provider is unavailable", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn complete_link(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Client(client): Client,
    Path(provider): Path<String>,
    ValidatedJson(request): ValidatedJson<CompleteLinkRequest>,
) -> Result<(StatusCode, Json<GamingAccountDto>), ApiError> {
    let provider = provider_id(provider)?;
    let query = url::form_urlencoded::parse(request.query.trim_start_matches('?').as_bytes())
        .into_owned()
        .collect();
    let outcome = state
        .linking
        .complete(&auth.user, &provider, query, &client, Utc::now())
        .await?;
    let status = if outcome.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json((&outcome.account).into())))
}

/// Links an account of a provider linked with a form, from the values of its inputs (see
/// `setup.link_form` in the provider catalog). Such accounts are public profiles: the provider
/// does not prove that they belong to the user. Links the account, or refreshes it when the
/// user had already linked it; its stored key is then replaced, or removed when none is given.
#[utoipa::path(
    post,
    path = "/api/v1/me/accounts/link/{provider}/form",
    tag = "me",
    security(("session" = [])),
    params(("provider" = String, Path, description = "Provider ID, for example `retroachievements`")),
    request_body = FormLinkRequest,
    responses(
        (status = 201, description = "Linked", body = GamingAccountDto),
        (status = 200, description = "Already linked; profile refreshed", body = GamingAccountDto),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "Unknown provider", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 409, description = "The provider cannot be linked with a form on this instance",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid values, no such account on the provider, or a \
            rejected key", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 503, description = "The provider is unavailable", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn link_with_form(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Client(client): Client,
    Path(provider): Path<String>,
    ValidatedJson(request): ValidatedJson<FormLinkRequest>,
) -> Result<(StatusCode, Json<GamingAccountDto>), ApiError> {
    let provider = provider_id(provider)?;
    let values = request
        .values
        .into_iter()
        .map(|(name, value)| (name, SecretString::from(value)))
        .collect();
    let outcome = state
        .linking
        .link_with_form(&auth.user, &provider, values, &client, Utc::now())
        .await?;
    let status = if outcome.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json((&outcome.account).into())))
}

/// The signed-in user.
#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "me",
    security(("session" = [])),
    responses(
        (status = 200, description = "The signed-in user", body = UserDto),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn me(CurrentUser(auth): CurrentUser) -> Json<UserDto> {
    Json((&auth.user).into())
}

/// The gaming accounts of the signed-in user, oldest link first.
#[utoipa::path(
    get,
    path = "/api/v1/me/accounts",
    tag = "me",
    security(("session" = [])),
    responses(
        (status = 200, description = "Linked accounts", body = GamingAccountListResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn list_accounts(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
) -> Result<Json<GamingAccountListResponse>, ApiError> {
    let accounts = state.accounts.list(&auth.user).await?;
    let overview = state.sync.overview(&auth.user).await?;
    Ok(Json(GamingAccountListResponse {
        accounts: accounts
            .iter()
            .map(|account| {
                let mut dto = GamingAccountDto::from(account);
                dto.sync = overview
                    .iter()
                    .find(|sync| sync.account_id == account.id)
                    .map(Into::into);
                dto
            })
            .collect(),
    }))
}

fn account_id(id: &str) -> Result<GamingAccountId, ApiError> {
    Uuid::parse_str(id)
        .map(GamingAccountId::from_uuid)
        .map_err(|_| ApiError::not_found("No gaming account with this ID exists."))
}

/// Queues a synchronization of the account now, or joins its queued or running one.
#[utoipa::path(
    post,
    path = "/api/v1/me/accounts/{id}/sync",
    tag = "me",
    security(("session" = [])),
    params(("id" = String, Path, description = "Gaming account ID")),
    responses(
        (status = 202, description = "Queued (or already queued or running)", body = SyncJobDto),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "No such account among the user's",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 409, description = "The account cannot be synchronized now",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn sync_account(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<SyncJobDto>), ApiError> {
    let job = state
        .sync
        .request(&auth.user, account_id(&id)?, Utc::now())
        .await?;
    Ok((StatusCode::ACCEPTED, Json((&job).into())))
}

/// The account's latest synchronizations, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/me/accounts/{id}/sync-runs",
    tag = "me",
    security(("session" = [])),
    params(("id" = String, Path, description = "Gaming account ID"), SyncRunsQuery),
    responses(
        (status = 200, description = "Latest runs", body = SyncRunListResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "No such account among the user's",
            body = crate::problem::Problem, content_type = "application/problem+json")
    )
)]
pub async fn sync_runs(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Path(id): Path<String>,
    query: Result<Query<SyncRunsQuery>, QueryRejection>,
) -> Result<Json<SyncRunListResponse>, ApiError> {
    let Query(query) =
        query.map_err(|_| ApiError::malformed_request("`limit` must be a positive integer."))?;
    let limit = query.limit.unwrap_or(10);
    if !(1..=50).contains(&limit) {
        return Err(ApiError::invalid_field("limit", "must be between 1 and 50"));
    }
    let runs = state
        .sync
        .history(&auth.user, account_id(&id)?, limit)
        .await?;
    Ok(Json(SyncRunListResponse {
        runs: runs.iter().map(Into::into).collect(),
    }))
}

/// Unlinks a gaming account and deletes its synchronized data and stored credential.
#[utoipa::path(
    delete,
    path = "/api/v1/me/accounts/{id}",
    tag = "me",
    security(("session" = [])),
    params(("id" = String, Path, description = "Gaming account ID")),
    responses(
        (status = 204, description = "Unlinked"),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "No such account among the user's",
            body = crate::problem::Problem, content_type = "application/problem+json")
    )
)]
pub async fn unlink_account(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Client(client): Client,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = Uuid::parse_str(&id)
        .map(GamingAccountId::from_uuid)
        .map_err(|_| ApiError::not_found("No gaming account with this ID exists."))?;
    state
        .accounts
        .unlink(&auth.user, id, &client, Utc::now())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/me", get(me))
        .route("/api/v1/me/accounts", get(list_accounts))
        .route("/api/v1/me/accounts/{id}", delete(unlink_account))
        .route("/api/v1/me/accounts/{id}/sync", post(sync_account))
        .route("/api/v1/me/accounts/{id}/sync-runs", get(sync_runs))
        .route("/api/v1/me/accounts/link/{provider}", post(begin_link))
        .route(
            "/api/v1/me/accounts/link/{provider}/complete",
            post(complete_link),
        )
        .route(
            "/api/v1/me/accounts/link/{provider}/form",
            post(link_with_form),
        )
}
