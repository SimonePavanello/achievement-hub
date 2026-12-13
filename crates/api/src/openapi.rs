//! OpenAPI document of the API, generated from the handlers with Utoipa.

use axum::routing::get;
use axum::{Json, Router};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::AppState;
use crate::problem::Problem;
use crate::routes::admin::{
    self, AuditEventDto, AuditLogResponse, ProviderConfigRequest, ProviderConfigResponse,
    RateLimitDto,
};
use crate::routes::auth::{
    self, AuthStatusResponse, LoginRequest, RegisterRequest, SessionResponse, UserDto, UserRoleDto,
};
use crate::routes::health::{
    self, DependencyCheck, HealthStatus, LivenessResponse, ReadinessResponse,
};
use crate::routes::library::{
    self, AchievementDto, CollectionDetailDto, CollectionDto, CollectionPartDto,
    CompletionAwardDto, GameDetailResponse, GameDto, GameListResponse, GameSort, RecentUnlockDto,
    SummaryResponse,
};
use crate::routes::me::{
    self, AccountSyncDto, CompleteLinkRequest, FormLinkRequest, GamingAccountDto,
    GamingAccountListResponse, LinkStartResponse, SyncJobDto, SyncRunDto, SyncRunListResponse,
};
use crate::routes::providers::{
    self, AuthMethodDto, CapabilityDto, IntegrationStatusDto, LinkFieldDto, LinkMethodDto,
    MetricDto, ProviderDto, ProviderListResponse, ProviderSetupDto,
};

/// Path at which the OpenAPI document is served.
pub const OPENAPI_PATH: &str = "/api-docs/openapi.json";

/// Declares the `session` bearer scheme used by authenticated endpoints.
struct SessionSecurity;

impl Modify for SessionSecurity {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some(
                        "Session token returned by /api/v1/auth/login or /api/v1/auth/register.",
                    ))
                    .build(),
            ),
        );
    }
}

/// The OpenAPI document. Add every new handler to `paths(...)`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "AchievementHub API",
        description = "Self-hosted, provider-agnostic achievement and trophy tracker. Errors use \
                       RFC 9457 problem details (application/problem+json)."
    ),
    modifiers(&SessionSecurity),
    paths(
        health::live,
        health::ready,
        providers::list_providers,
        providers::get_provider,
        auth::status,
        auth::register,
        auth::login,
        auth::logout,
        me::me,
        me::list_accounts,
        me::unlink_account,
        me::begin_link,
        me::complete_link,
        me::link_with_form,
        me::sync_account,
        me::sync_runs,
        library::summary,
        library::list_games,
        library::game_detail,
        admin::get_provider_config,
        admin::put_provider_config,
        admin::audit_log
    ),
    components(schemas(
        HealthStatus,
        LivenessResponse,
        ReadinessResponse,
        DependencyCheck,
        ProviderListResponse,
        ProviderDto,
        ProviderSetupDto,
        LinkMethodDto,
        LinkFieldDto,
        MetricDto,
        IntegrationStatusDto,
        AuthMethodDto,
        CapabilityDto,
        AuthStatusResponse,
        RegisterRequest,
        LoginRequest,
        SessionResponse,
        UserDto,
        UserRoleDto,
        GamingAccountDto,
        GamingAccountListResponse,
        LinkStartResponse,
        CompleteLinkRequest,
        FormLinkRequest,
        AccountSyncDto,
        SyncJobDto,
        SyncRunDto,
        SyncRunListResponse,
        SummaryResponse,
        RecentUnlockDto,
        GameListResponse,
        GameDto,
        GameSort,
        GameDetailResponse,
        AchievementDto,
        CollectionDto,
        CollectionDetailDto,
        CompletionAwardDto,
        CollectionPartDto,
        ProviderConfigRequest,
        ProviderConfigResponse,
        RateLimitDto,
        AuditEventDto,
        AuditLogResponse,
        Problem
    )),
    tags(
        (name = "system", description = "Liveness and readiness of the service"),
        (name = "providers", description = "Gaming providers and the state of their integration"),
        (name = "auth", description = "AchievementHub accounts and sessions"),
        (name = "me", description = "The signed-in user and their gaming accounts"),
        (name = "admin", description = "Administration of the instance (administrator only)")
    )
)]
pub struct ApiDoc;

/// Serves the OpenAPI document as JSON.
pub fn router() -> Router<AppState> {
    Router::new().route(OPENAPI_PATH, get(openapi_json))
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
