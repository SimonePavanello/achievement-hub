//! Administration of the instance. Only the administrator (the first user) may call these.
//!
//! * `GET /api/v1/admin/providers/{id}/config`: the provider's setup on this instance.
//! * `PUT /api/v1/admin/providers/{id}/config`: enables or disables the provider and tunes its
//!   sync interval and outbound rate limit (never above the provider's published limits).
//! * `GET /api/v1/admin/audit-log`: the newest security events.

use std::collections::BTreeMap;
use std::time::Duration;

use ah_application::domain::{AuditAction, AuditEvent, ProviderId};
use ah_application::persistence::ProviderConfigOverrides;
use ah_application::provider_config::ProviderSetup;
use ah_application::provider_sdk::RateLimitPolicy;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use validator::Validate;

use crate::AppState;
use crate::extract::{AdminUser, Client, ValidatedJson};
use crate::problem::ApiError;

/// Most audit events returned at once.
pub const MAX_AUDIT_EVENTS: u32 = 200;

/// An outbound request budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
pub struct RateLimitDto {
    /// Requests per window.
    #[validate(range(min = 1, message = "must be at least 1"))]
    pub max_requests: u32,
    /// Window length in seconds.
    #[validate(range(min = 1, max = 86_400, message = "must be between 1 and 86400 seconds"))]
    pub per_seconds: u32,
    /// Requests per day. Required when the provider publishes a daily cap, and never above it.
    #[validate(range(min = 1, message = "must be at least 1"))]
    pub daily_cap: Option<u32>,
}

impl From<RateLimitPolicy> for RateLimitDto {
    fn from(policy: RateLimitPolicy) -> Self {
        Self {
            max_requests: policy.max_requests,
            per_seconds: u32::try_from(policy.per.as_secs()).unwrap_or(u32::MAX),
            daily_cap: policy.daily_cap,
        }
    }
}

impl From<RateLimitDto> for RateLimitPolicy {
    fn from(dto: RateLimitDto) -> Self {
        Self {
            max_requests: dto.max_requests,
            per: Duration::from_secs(u64::from(dto.per_seconds)),
            daily_cap: dto.daily_cap,
        }
    }
}

/// How a provider is set up on this instance. Never contains secret values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProviderConfigResponse {
    pub provider: String,
    pub enabled: bool,
    /// Every required instance setting is present.
    pub configured: bool,
    /// Names of the missing environment variables.
    pub missing_settings: Vec<String>,
    /// Minutes between scheduled syncs.
    pub sync_interval_minutes: u64,
    /// The outbound request budget in force.
    pub rate_limit: Option<RateLimitDto>,
}

impl From<&ProviderSetup> for ProviderConfigResponse {
    fn from(setup: &ProviderSetup) -> Self {
        Self {
            provider: setup.provider.to_string(),
            enabled: setup.enabled,
            configured: setup.configured,
            missing_settings: setup.missing_settings.clone(),
            sync_interval_minutes: setup.sync_interval.as_secs() / 60,
            rate_limit: setup.rate_limit.map(Into::into),
        }
    }
}

/// Operator settings for a provider.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Validate, ToSchema)]
pub struct ProviderConfigRequest {
    /// Disabled providers are not synchronized and cannot be linked.
    pub enabled: bool,
    /// Minutes between scheduled syncs, 15 to 10080 (one week). `null` keeps the default.
    #[validate(range(
        min = 15,
        max = 10_080,
        message = "must be between 15 and 10080 minutes"
    ))]
    pub sync_interval_minutes: Option<u32>,
    /// A stricter request budget than the provider's. `null` keeps the provider's.
    #[validate(nested)]
    pub rate_limit: Option<RateLimitDto>,
}

/// A recorded security event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuditEventDto {
    pub id: String,
    pub occurred_at: DateTime<Utc>,
    /// For example `auth.login_failed`.
    pub action: String,
    /// The user who acted, when known.
    pub actor_user_id: Option<String>,
    pub target_type: Option<String>,
    pub target_id: Option<String>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// Non-secret details, such as the reason of a failed sign-in.
    pub metadata: BTreeMap<String, String>,
}

impl From<&AuditEvent> for AuditEventDto {
    fn from(event: &AuditEvent) -> Self {
        Self {
            id: event.id.to_string(),
            occurred_at: event.occurred_at,
            action: event.action.as_str().to_owned(),
            actor_user_id: event.actor.map(|actor| actor.to_string()),
            target_type: event.target.as_ref().map(|target| target.kind.clone()),
            target_id: event.target.as_ref().map(|target| target.id.clone()),
            ip: event.ip.clone(),
            user_agent: event.user_agent.clone(),
            metadata: event.metadata.clone(),
        }
    }
}

/// The newest audit events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuditLogResponse {
    pub events: Vec<AuditEventDto>,
}

/// Paging of the audit log.
#[derive(Debug, Clone, Copy, Deserialize, IntoParams)]
pub struct AuditLogQuery {
    /// How many events, newest first: 1 to 200, default 50.
    pub limit: Option<u32>,
}

fn provider_id(id: String) -> Result<ProviderId, ApiError> {
    ProviderId::new(id).map_err(|_| ApiError::not_found("No provider with this ID exists."))
}

/// A provider's setup on this instance.
#[utoipa::path(
    get,
    path = "/api/v1/admin/providers/{id}/config",
    tag = "admin",
    security(("session" = [])),
    params(("id" = String, Path, description = "Provider ID, for example `steam`")),
    responses(
        (status = 200, description = "The provider's setup", body = ProviderConfigResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 403, description = "Not the administrator", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "Unknown provider", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn get_provider_config(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Result<Json<ProviderConfigResponse>, ApiError> {
    let setup = state.provider_settings.setup(&provider_id(id)?).await?;
    Ok(Json((&setup).into()))
}

/// Changes a provider's setup on this instance.
#[utoipa::path(
    put,
    path = "/api/v1/admin/providers/{id}/config",
    tag = "admin",
    security(("session" = [])),
    params(("id" = String, Path, description = "Provider ID, for example `steam`")),
    request_body = ProviderConfigRequest,
    responses(
        (status = 200, description = "The new setup", body = ProviderConfigResponse),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 403, description = "Not the administrator", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 404, description = "Unknown provider", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 409, description = "The provider cannot be integrated",
            body = crate::problem::Problem, content_type = "application/problem+json"),
        (status = 422, description = "Invalid or too permissive settings",
            body = crate::problem::Problem, content_type = "application/problem+json")
    )
)]
pub async fn put_provider_config(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Client(client): Client,
    Path(id): Path<String>,
    ValidatedJson(request): ValidatedJson<ProviderConfigRequest>,
) -> Result<Json<ProviderConfigResponse>, ApiError> {
    let provider = provider_id(id)?;
    let overrides = ProviderConfigOverrides {
        provider: provider.clone(),
        enabled: request.enabled,
        sync_interval: request
            .sync_interval_minutes
            .map(|minutes| Duration::from_secs(u64::from(minutes) * 60)),
        rate_limit: request.rate_limit.map(Into::into),
    };
    let setup = state.provider_settings.update(overrides).await?;

    let mut event = AuditEvent::new(AuditAction::ProviderConfigUpdated, Utc::now())
        .with_actor(admin.user.id)
        .with_target("provider", provider.to_string())
        .with_client(client.ip, client.user_agent)
        .with_metadata("enabled", request.enabled.to_string());
    if let Some(minutes) = request.sync_interval_minutes {
        event = event.with_metadata("sync_interval_minutes", minutes.to_string());
    }
    if let Some(limit) = request.rate_limit {
        event = event.with_metadata(
            "rate_limit",
            format!(
                "{}/{}s, daily {}",
                limit.max_requests,
                limit.per_seconds,
                limit
                    .daily_cap
                    .map_or_else(|| "unlimited".to_owned(), |cap| cap.to_string())
            ),
        );
    }
    state.auth.record(event).await;

    Ok(Json((&setup).into()))
}

/// The newest security events: registrations, sign-ins (failed and throttled too), sign-outs,
/// configuration changes and unlinked accounts.
#[utoipa::path(
    get,
    path = "/api/v1/admin/audit-log",
    tag = "admin",
    security(("session" = [])),
    params(AuditLogQuery),
    responses(
        (status = 200, description = "Newest events first", body = AuditLogResponse),
        (status = 400, description = "Invalid query", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 401, description = "No valid session", body = crate::problem::Problem,
            content_type = "application/problem+json"),
        (status = 403, description = "Not the administrator", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn audit_log(
    State(state): State<AppState>,
    _admin: AdminUser,
    query: Result<Query<AuditLogQuery>, QueryRejection>,
) -> Result<Json<AuditLogResponse>, ApiError> {
    let Query(query) =
        query.map_err(|_| ApiError::malformed_request("`limit` must be a positive integer."))?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=MAX_AUDIT_EVENTS).contains(&limit) {
        return Err(ApiError::invalid_field(
            "limit",
            format!("must be between 1 and {MAX_AUDIT_EVENTS}"),
        ));
    }
    let events = state.audit.recent(limit).await?;
    Ok(Json(AuditLogResponse {
        events: events.iter().map(Into::into).collect(),
    }))
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/admin/providers/{id}/config",
            get(get_provider_config).put(put_provider_config),
        )
        .route("/api/v1/admin/audit-log", get(audit_log))
}
