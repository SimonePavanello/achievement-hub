//! HTTP API of AchievementHub.
//!
//! This crate is the presentation layer and the composition root. It translates HTTP requests
//! into application use cases and maps the results to JSON DTOs documented with OpenAPI.

pub mod catalog;
pub mod extract;
pub mod openapi;
pub mod problem;
pub mod routes;

use std::sync::Arc;
use std::time::Duration;

use ah_application::accounts::AccountService;
use ah_application::auth::AuthService;
use ah_application::linking::LinkingService;
use ah_application::persistence::AuditLog;
use ah_application::progress::ProgressQueries;
use ah_application::provider_config::ProviderSettingsService;
use ah_application::providers::ProviderRegistry;
use ah_application::sync::SyncService;
use ah_application::system::SystemStatusService;
use axum::Router;
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::header::{self, InvalidHeaderValue};
use axum::http::{HeaderValue, Method, Request};
use tower::ServiceBuilder;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

/// Shared state available to every handler.
#[derive(Clone)]
pub struct AppState {
    pub system: Arc<SystemStatusService>,
    pub providers: Arc<ProviderRegistry>,
    pub provider_settings: Arc<ProviderSettingsService>,
    pub auth: Arc<AuthService>,
    pub accounts: Arc<AccountService>,
    pub linking: Arc<LinkingService>,
    pub sync: Arc<SyncService>,
    pub progress: Arc<ProgressQueries>,
    pub audit: Arc<dyn AuditLog>,
    /// Take the client IP from `X-Forwarded-For` (`AH_TRUST_FORWARDED_FOR`).
    pub trust_forwarded_for: bool,
}

/// Largest accepted request body. No endpoint needs more.
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// HTTP-level configuration of the router.
#[derive(Debug, Clone, Default)]
pub struct HttpConfig {
    /// Origins allowed to call the API from a browser. Empty means no cross-origin access.
    pub cors_allowed_origins: Vec<HeaderValue>,
}

impl HttpConfig {
    /// Builds the configuration from validated origin strings.
    pub fn from_origins(origins: &[String]) -> Result<Self, InvalidHeaderValue> {
        let cors_allowed_origins = origins
            .iter()
            .map(|origin| HeaderValue::from_str(origin))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            cors_allowed_origins,
        })
    }
}

/// Builds the complete router with all middleware.
pub fn build_router(state: AppState, config: &HttpConfig) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(config.cors_allowed_origins.clone()))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION])
        .allow_credentials(true)
        .max_age(Duration::from_secs(600));

    let trace = TraceLayer::new_for_http().make_span_with(|request: &Request<Body>| {
        let request_id = request
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("-");
        // Only the path is recorded: query strings can carry tokens (OpenID and OAuth callbacks).
        tracing::info_span!(
            "http_request",
            method = %request.method(),
            path = %request.uri().path(),
            request_id = %request_id
        )
    });

    Router::new()
        .merge(routes::health::router())
        .merge(routes::providers::router())
        .merge(routes::auth::router())
        .merge(routes::me::router())
        .merge(routes::library::router())
        .merge(routes::admin::router())
        .merge(openapi::router())
        .fallback(problem::not_found_fallback)
        .with_state(state)
        .layer(
            ServiceBuilder::new()
                .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
                .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
                .layer(trace)
                .layer(PropagateRequestIdLayer::x_request_id())
                .layer(SetResponseHeaderLayer::overriding(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ))
                .layer(SetResponseHeaderLayer::overriding(
                    header::X_FRAME_OPTIONS,
                    HeaderValue::from_static("DENY"),
                ))
                .layer(SetResponseHeaderLayer::overriding(
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                ))
                // Responses can carry session tokens and personal data: never cache them.
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-store"),
                ))
                .layer(cors),
        )
}
