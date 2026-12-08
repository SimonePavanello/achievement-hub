//! OpenAPI document of the API, generated from the handlers with Utoipa.

use axum::routing::get;
use axum::{Json, Router};
use utoipa::OpenApi;

use crate::AppState;
use crate::routes::health::{
    self, DependencyCheck, HealthStatus, LivenessResponse, ReadinessResponse,
};

/// Path at which the OpenAPI document is served.
pub const OPENAPI_PATH: &str = "/api-docs/openapi.json";

/// The OpenAPI document. Add every new handler to `paths(...)`.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "AchievementHub API",
        description = "Self-hosted, provider-agnostic achievement and trophy tracker."
    ),
    paths(health::live, health::ready),
    components(schemas(HealthStatus, LivenessResponse, ReadinessResponse, DependencyCheck)),
    tags((name = "system", description = "Liveness and readiness of the service"))
)]
pub struct ApiDoc;

/// Serves the OpenAPI document as JSON.
pub fn router() -> Router<AppState> {
    Router::new().route(OPENAPI_PATH, get(openapi_json))
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
