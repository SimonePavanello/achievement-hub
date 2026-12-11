//! The signed-in user and their linked gaming accounts.
//!
//! * `GET    /api/v1/me`: the signed-in user.
//! * `GET    /api/v1/me/accounts`: their gaming accounts.
//! * `DELETE /api/v1/me/accounts/{id}`: unlinks one, with its synchronized data.

use ah_application::domain::{GamingAccount, GamingAccountId};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::AppState;
use crate::extract::{Client, CurrentUser};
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
        }
    }
}

/// The gaming accounts of the signed-in user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct GamingAccountListResponse {
    pub accounts: Vec<GamingAccountDto>,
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
    Ok(Json(GamingAccountListResponse {
        accounts: accounts.iter().map(Into::into).collect(),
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
}
