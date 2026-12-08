//! HTTP-level tests of the router. No network or database: dependencies are fake probes.

use std::sync::Arc;
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router};
use ah_application::system::{HealthProbe, ProbeError, SystemStatusService};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use serde_json::Value;
use tower::ServiceExt;

struct StaticProbe {
    healthy: bool,
}

#[async_trait]
impl HealthProbe for StaticProbe {
    fn name(&self) -> &'static str {
        "database"
    }

    async fn check(&self) -> Result<(), ProbeError> {
        if self.healthy {
            Ok(())
        } else {
            Err(ProbeError::new("database unreachable"))
        }
    }
}

fn app_with(healthy: bool, config: &HttpConfig) -> Router {
    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(StaticProbe { healthy })];
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, Duration::from_secs(1))),
    };
    build_router(state, config)
}

fn app(healthy: bool) -> Router {
    app_with(healthy, &HttpConfig::default())
}

async fn send(app: Router, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = app.oneshot(request).await.expect("router is infallible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body is readable");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("body is JSON")
    };
    (status, headers, json)
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("valid request")
}

#[tokio::test]
async fn liveness_does_not_depend_on_the_database() {
    let (status, _, body) = send(app(false), get("/health/live")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "up");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn readiness_is_ok_when_dependencies_are_up() {
    let (status, _, body) = send(app(true), get("/health/ready")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "up");
    assert_eq!(body["checks"][0]["name"], "database");
    assert_eq!(body["checks"][0]["status"], "up");
    assert!(body["checks"][0].get("error").is_none());
}

#[tokio::test]
async fn readiness_is_unavailable_when_a_dependency_is_down() {
    let (status, _, body) = send(app(false), get("/health/ready")).await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["status"], "down");
    assert_eq!(body["checks"][0]["status"], "down");
    assert_eq!(body["checks"][0]["error"], "database unreachable");
}

#[tokio::test]
async fn responses_carry_a_request_id_and_security_headers() {
    let (_, headers, _) = send(app(true), get("/health/live")).await;

    let request_id = headers
        .get("x-request-id")
        .expect("x-request-id is set")
        .to_str()
        .unwrap();
    assert!(!request_id.is_empty());
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
}

#[tokio::test]
async fn an_incoming_request_id_is_preserved() {
    let request = Request::builder()
        .uri("/health/live")
        .header("x-request-id", "test-request-42")
        .body(Body::empty())
        .unwrap();
    let (_, headers, _) = send(app(true), request).await;

    assert_eq!(headers["x-request-id"], "test-request-42");
}

#[tokio::test]
async fn cors_is_closed_by_default() {
    let request = Request::builder()
        .method(Method::OPTIONS)
        .uri("/health/live")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .body(Body::empty())
        .unwrap();
    let (_, headers, _) = send(app(true), request).await;

    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
}

#[tokio::test]
async fn cors_allows_configured_origins_only() {
    let config = HttpConfig {
        cors_allowed_origins: vec![HeaderValue::from_static("http://localhost:3000")],
    };

    let allowed = Request::builder()
        .uri("/health/live")
        .header(header::ORIGIN, "http://localhost:3000")
        .body(Body::empty())
        .unwrap();
    let (_, headers, _) = send(app_with(true, &config), allowed).await;
    assert_eq!(
        headers[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://localhost:3000"
    );

    let denied = Request::builder()
        .uri("/health/live")
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let (_, headers, _) = send(app_with(true, &config), denied).await;
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
}

#[tokio::test]
async fn serves_the_openapi_document() {
    let (status, _, body) = send(app(true), get("/api-docs/openapi.json")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["info"]["title"], "AchievementHub API");
    assert!(body["paths"]["/health/live"]["get"].is_object());
    assert!(body["paths"]["/health/ready"]["get"].is_object());
    assert!(body["components"]["schemas"]["ReadinessResponse"].is_object());
}

#[tokio::test]
async fn unknown_routes_return_404() {
    let (status, _, _) = send(app(true), get("/does-not-exist")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
