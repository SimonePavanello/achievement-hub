//! Liveness and readiness endpoints.
//!
//! * `GET /health/live`: the process is running. It never touches dependencies, so an
//!   orchestrator does not restart the API just because PostgreSQL is briefly down.
//! * `GET /health/ready`: every dependency is reachable. Returns `503` otherwise.

use ah_application::system::{ComponentCheck, ComponentStatus, Readiness};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;

/// Version of the running API, taken from `Cargo.toml`.
pub const API_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Health of the service or of one dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Up,
    Down,
}

impl From<ComponentStatus> for HealthStatus {
    fn from(status: ComponentStatus) -> Self {
        match status {
            ComponentStatus::Up => Self::Up,
            ComponentStatus::Down => Self::Down,
        }
    }
}

/// Liveness report.
#[derive(Debug, Serialize, ToSchema)]
pub struct LivenessResponse {
    /// Always `up` when the process can answer.
    pub status: HealthStatus,
    /// Version of the running API.
    pub version: String,
}

/// Readiness report.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReadinessResponse {
    /// `up` only if every dependency is `up`.
    pub status: HealthStatus,
    /// Version of the running API.
    pub version: String,
    /// One entry per dependency.
    pub checks: Vec<DependencyCheck>,
}

/// Result of checking one dependency.
#[derive(Debug, Serialize, ToSchema)]
pub struct DependencyCheck {
    /// Dependency name, for example `database`.
    pub name: String,
    pub status: HealthStatus,
    /// Time the check took, in milliseconds.
    pub latency_ms: u64,
    /// Sanitized reason when the dependency is down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl From<ComponentCheck> for DependencyCheck {
    fn from(check: ComponentCheck) -> Self {
        Self {
            name: check.name.to_owned(),
            status: check.status.into(),
            latency_ms: u64::try_from(check.latency.as_millis()).unwrap_or(u64::MAX),
            error: check.error,
        }
    }
}

impl From<Readiness> for ReadinessResponse {
    fn from(readiness: Readiness) -> Self {
        Self {
            status: readiness.status.into(),
            version: API_VERSION.to_owned(),
            checks: readiness
                .checks
                .into_iter()
                .map(DependencyCheck::from)
                .collect(),
        }
    }
}

/// Reports that the process is running.
#[utoipa::path(
    get,
    path = "/health/live",
    tag = "system",
    responses(
        (status = 200, description = "The process is running", body = LivenessResponse)
    )
)]
pub async fn live() -> Json<LivenessResponse> {
    Json(LivenessResponse {
        status: HealthStatus::Up,
        version: API_VERSION.to_owned(),
    })
}

/// Reports whether every dependency is reachable.
#[utoipa::path(
    get,
    path = "/health/ready",
    tag = "system",
    responses(
        (status = 200, description = "All dependencies are reachable", body = ReadinessResponse),
        (status = 503, description = "At least one dependency is unavailable", body = ReadinessResponse)
    )
)]
pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<ReadinessResponse>) {
    let readiness = state.system.readiness().await;
    let status = if readiness.is_ready() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(ReadinessResponse::from(readiness)))
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
}
