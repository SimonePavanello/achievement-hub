//! OpenAPI document of the API, generated from the handlers with Utoipa.

use axum::routing::get;
use axum::{Json, Router};
use utoipa::OpenApi;

use crate::AppState;
use crate::problem::Problem;
use crate::routes::health::{
    self, DependencyCheck, HealthStatus, LivenessResponse, ReadinessResponse,
};
use crate::routes::providers::{
    self, AuthMethodDto, CapabilityDto, IntegrationStatusDto, MetricDto, ProviderDto,
    ProviderListResponse, ProviderSetupDto,
};

/// Path at which the OpenAPI document is served.
pub const OPENAPI_PATH: &str = "/api-docs/openapi.json";

/// The OpenAPI document. Add every new handler to `paths(...)`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "AchievementHub API",
        description = "Self-hosted, provider-agnostic achievement and trophy tracker. Errors use \
                       RFC 9457 problem details (application/problem+json)."
    ),
    paths(
        health::live,
        health::ready,
        providers::list_providers,
        providers::get_provider
    ),
    components(schemas(
        HealthStatus,
        LivenessResponse,
        ReadinessResponse,
        DependencyCheck,
        ProviderListResponse,
        ProviderDto,
        ProviderSetupDto,
        MetricDto,
        IntegrationStatusDto,
        AuthMethodDto,
        CapabilityDto,
        Problem
    )),
    tags(
        (name = "system", description = "Liveness and readiness of the service"),
        (name = "providers", description = "Gaming providers and the state of their integration")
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
