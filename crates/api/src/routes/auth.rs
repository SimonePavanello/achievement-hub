//! AchievementHub accounts and sessions (not gaming accounts).
//!
//! * `GET  /api/v1/auth/status`: whether the instance needs its first user or accepts sign-ups.
//! * `POST /api/v1/auth/register`: creates an account (the first one is the administrator)
//!   and returns a session.
//! * `POST /api/v1/auth/login`: returns a session for an email and password.
//! * `POST /api/v1/auth/logout`: ends the current session.
//!
//! Sessions are opaque bearer tokens (`Authorization: Bearer <token>`). The web app keeps the
//! token in an HttpOnly cookie and never exposes it to browser scripts.

use ah_application::auth::{AuthStatus, IssuedSession, Registration};
use ah_application::domain::{User, UserRole};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::AppState;
use crate::extract::{Client, CurrentUser, ValidatedJson};
use crate::problem::ApiError;

/// Role of an AchievementHub user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UserRoleDto {
    /// Manages the instance (provider configuration, audit log). The first user.
    Admin,
    Member,
}

impl From<UserRole> for UserRoleDto {
    fn from(role: UserRole) -> Self {
        match role {
            UserRole::Admin => Self::Admin,
            UserRole::Member => Self::Member,
        }
    }
}

/// An AchievementHub user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct UserDto {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub role: UserRoleDto,
    pub created_at: DateTime<Utc>,
}

impl From<&User> for UserDto {
    fn from(user: &User) -> Self {
        Self {
            id: user.id.to_string(),
            email: user.email.as_str().to_owned(),
            display_name: user.display_name.clone(),
            role: user.role.into(),
            created_at: user.created_at,
        }
    }
}

/// Whether the instance accepts new accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuthStatusResponse {
    /// No account exists yet: the next registration creates the administrator.
    pub setup_required: bool,
    /// Registration is possible right now.
    pub registration_open: bool,
}

impl From<AuthStatus> for AuthStatusResponse {
    fn from(status: AuthStatus) -> Self {
        Self {
            setup_required: status.setup_required,
            registration_open: status.registration_open,
        }
    }
}

/// A new account.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RegisterRequest {
    #[validate(
        length(max = 254, message = "must contain at most 254 characters"),
        email(message = "must be a valid email address")
    )]
    pub email: String,
    #[validate(length(min = 1, max = 64, message = "must contain 1 to 64 characters"))]
    pub display_name: String,
    /// 12 to 128 characters; any characters, no composition rules.
    #[schema(value_type = String, format = Password)]
    pub password: SecretString,
}

/// Email and password.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct LoginRequest {
    #[validate(length(min = 1, max = 254, message = "must contain 1 to 254 characters"))]
    pub email: String,
    #[schema(value_type = String, format = Password)]
    pub password: SecretString,
}

/// A new session. The token is returned once and is not stored by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionResponse {
    /// Bearer token for `Authorization: Bearer <token>`. Keep it secret.
    pub token: String,
    /// When the session ends unless it is used earlier (use extends it, up to
    /// `absolute_expires_at`).
    pub expires_at: DateTime<Utc>,
    /// When the session ends at the latest. Clients may keep the token until then.
    pub absolute_expires_at: DateTime<Utc>,
    pub user: UserDto,
}

impl SessionResponse {
    fn new(user: &User, session: IssuedSession) -> Self {
        Self {
            token: session.token.expose_secret().to_owned(),
            expires_at: session.expires_at,
            absolute_expires_at: session.absolute_expires_at,
            user: user.into(),
        }
    }
}

/// Whether the instance accepts new accounts.
#[utoipa::path(
    get,
    path = "/api/v1/auth/status",
    tag = "auth",
    responses(
        (status = 200, description = "Registration state", body = AuthStatusResponse)
    )
)]
pub async fn status(State(state): State<AppState>) -> Result<Json<AuthStatusResponse>, ApiError> {
    Ok(Json(state.auth.status().await?.into()))
}

/// Creates an account and signs it in. The first account of an instance is its administrator;
/// after that, registration is closed unless the operator sets `AH_REGISTRATION_OPEN=true`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    tag = "auth",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Account created and signed in", body = SessionResponse),
        (status = 400, description = "Malformed body", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 403, description = "Registration is closed", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 409, description = "The email is already registered",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn register(
    State(state): State<AppState>,
    Client(client): Client,
    ValidatedJson(request): ValidatedJson<RegisterRequest>,
) -> Result<(StatusCode, Json<SessionResponse>), ApiError> {
    let registration = Registration {
        email: request.email,
        display_name: request.display_name,
        password: request.password,
    };
    let (user, session) = state
        .auth
        .register(registration, &client, Utc::now())
        .await?;
    tracing::info!(user = %user.id, role = user.role.as_str(), "user registered");
    Ok((
        StatusCode::CREATED,
        Json(SessionResponse::new(&user, session)),
    ))
}

/// Signs in. The answer does not reveal whether the email is registered.
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Signed in", body = SessionResponse),
        (status = 401, description = "Invalid email or password", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 429, description = "Too many attempts; see Retry-After",
            body = crate::problem::Problem, content_type = "application/problem+json")
    )
)]
pub async fn login(
    State(state): State<AppState>,
    Client(client): Client,
    ValidatedJson(request): ValidatedJson<LoginRequest>,
) -> Result<Json<SessionResponse>, ApiError> {
    let (user, session) = state
        .auth
        .login(&request.email, &request.password, &client, Utc::now())
        .await?;
    Ok(Json(SessionResponse::new(&user, session)))
}

/// Ends the current session.
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    security(("session" = [])),
    responses(
        (status = 204, description = "Signed out"),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn logout(
    State(state): State<AppState>,
    CurrentUser(auth): CurrentUser,
    Client(client): Client,
) -> Result<StatusCode, ApiError> {
    state.auth.logout(&auth, &client, Utc::now()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/status", get(status))
        .route("/api/v1/auth/register", post(register))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/logout", post(logout))
}
