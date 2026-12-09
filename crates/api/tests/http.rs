//! HTTP-level tests of the router. No network or database: dependencies are fakes and the
//! built-in provider catalog.

use std::sync::Arc;
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router, catalog};
use ah_application::domain::ProviderId;
use ah_application::persistence::{
    ProviderConfigOverrides, ProviderConfigRepository, RepositoryError,
};
use ah_application::provider_config::{InstanceSettingSource, ProviderSettingsService};
use ah_application::system::{HealthProbe, ProbeError, SystemStatusService};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use secrecy::SecretString;
use serde_json::{Value, json};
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

/// Provider overrides: none stored, or a failing database.
struct Overrides {
    available: bool,
}

#[async_trait]
impl ProviderConfigRepository for Overrides {
    async fn get(
        &self,
        _: &ProviderId,
    ) -> Result<Option<ProviderConfigOverrides>, RepositoryError> {
        self.list().await.map(|_| None)
    }
    async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError> {
        if self.available {
            Ok(Vec::new())
        } else {
            Err(RepositoryError::Unavailable("database down".into()))
        }
    }
    async fn upsert(&self, _: &ProviderConfigOverrides) -> Result<(), RepositoryError> {
        unimplemented!("not used by HTTP tests")
    }
}

/// Instance settings: only the Steam key, when `steam_key` is true.
struct Settings {
    steam_key: bool,
}

impl InstanceSettingSource for Settings {
    fn get(&self, key: &str) -> Option<SecretString> {
        (self.steam_key && key == "STEAM_WEB_API_KEY")
            .then(|| SecretString::from("steam-secret-value".to_owned()))
    }
}

struct Setup {
    healthy: bool,
    database_for_overrides: bool,
    steam_key: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            healthy: true,
            database_for_overrides: true,
            steam_key: false,
        }
    }
}

fn build(setup: Setup, config: &HttpConfig) -> Router {
    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(StaticProbe {
        healthy: setup.healthy,
    })];
    let providers = Arc::new(catalog::provider_registry().expect("catalog is valid"));
    let provider_settings = Arc::new(ProviderSettingsService::new(
        providers.clone(),
        Arc::new(Overrides {
            available: setup.database_for_overrides,
        }),
        Arc::new(Settings {
            steam_key: setup.steam_key,
        }),
    ));
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, Duration::from_secs(1))),
        providers,
        provider_settings,
    };
    build_router(state, config)
}

fn app_with(healthy: bool, config: &HttpConfig) -> Router {
    build(
        Setup {
            healthy,
            ..Setup::default()
        },
        config,
    )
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
    assert!(body["paths"]["/api/v1/providers"]["get"].is_object());
    assert!(body["paths"]["/api/v1/providers/{id}"]["get"].is_object());
    assert!(body["components"]["schemas"]["ProviderDto"].is_object());
    assert!(body["components"]["schemas"]["Problem"].is_object());
}

#[tokio::test]
async fn unknown_routes_return_a_problem() {
    let (status, headers, body) = send(app(true), get("/does-not-exist")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(body["type"], "urn:achievementhub:problem:not-found");
    assert_eq!(body["status"], 404);
}

#[tokio::test]
async fn lists_every_provider_in_catalog_order() {
    let (status, _, body) = send(app(true), get("/api/v1/providers")).await;
    assert_eq!(status, StatusCode::OK);

    let providers = body["providers"].as_array().expect("providers array");
    let ids: Vec<&str> = providers
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "steam",
            "retroachievements",
            "playstation",
            "xbox",
            "gog",
            "epic-games",
            "ubisoft-connect",
            "ea-app",
            "nintendo"
        ]
    );
    assert!(providers.iter().all(|p| p["status"] != "available"));
}

#[tokio::test]
async fn describes_planned_providers_with_their_capabilities() {
    let (status, _, steam) = send(app(true), get("/api/v1/providers/steam")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(steam["name"], "Steam");
    assert_eq!(steam["status"], "planned");
    assert_eq!(steam["auth_methods"], serde_json::json!(["openid2"]));
    assert!(
        steam["capabilities"]
            .as_array()
            .unwrap()
            .contains(&Value::from("global_rarity"))
    );
    assert_eq!(steam["metrics"], serde_json::json!([]));
    assert_eq!(steam["unavailable_reason"], Value::Null);

    let (_, _, ra) = send(app(true), get("/api/v1/providers/retroachievements")).await;
    assert_eq!(
        ra["metrics"],
        serde_json::json!([
            { "kind": "retroachievements:points", "label": "Points" },
            { "kind": "retroachievements:retropoints", "label": "RetroPoints" }
        ])
    );
}

#[tokio::test]
async fn explains_unavailable_providers() {
    let (_, _, psn) = send(app(true), get("/api/v1/providers/playstation")).await;
    assert_eq!(psn["status"], "unavailable");
    assert!(
        psn["unavailable_reason"]
            .as_str()
            .unwrap()
            .contains("no public trophy API")
    );
    assert_eq!(psn["capabilities"], serde_json::json!([]));
    assert_eq!(psn["auth_methods"], serde_json::json!([]));
}

#[tokio::test]
async fn unknown_or_malformed_provider_ids_are_not_found() {
    for uri in ["/api/v1/providers/sega", "/api/v1/providers/Not%20Valid"] {
        let (status, headers, body) = send(app(true), get(uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
        assert_eq!(body["detail"], "No provider with this ID exists.");
    }
}

#[tokio::test]
async fn reports_missing_instance_settings_by_name_only() {
    let (_, _, steam) = send(app(true), get("/api/v1/providers/steam")).await;
    assert_eq!(
        steam["setup"],
        json!({ "enabled": true, "configured": false, "missing_settings": ["STEAM_WEB_API_KEY"] })
    );

    let configured = build(
        Setup {
            steam_key: true,
            ..Setup::default()
        },
        &HttpConfig::default(),
    );
    let (_, _, body) = send(configured, get("/api/v1/providers")).await;
    let text = body.to_string();
    assert!(
        !text.contains("steam-secret-value"),
        "secret values never leave the server"
    );
    assert_eq!(
        body["providers"][0]["setup"],
        json!({ "enabled": true, "configured": true, "missing_settings": [] })
    );
    assert_eq!(
        body["providers"][1]["setup"]["missing_settings"],
        json!(["RA_WEB_API_KEY"])
    );
}

#[tokio::test]
async fn unavailable_providers_have_no_setup() {
    let (_, _, psn) = send(app(true), get("/api/v1/providers/playstation")).await;
    assert_eq!(psn["setup"], Value::Null);
}

#[tokio::test]
async fn the_catalog_survives_a_database_failure_without_guessing_the_setup() {
    let broken = build(
        Setup {
            database_for_overrides: false,
            ..Setup::default()
        },
        &HttpConfig::default(),
    );
    let (status, _, body) = send(broken, get("/api/v1/providers")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["providers"].as_array().unwrap().len(), 9);
    assert_eq!(body["providers"][0]["setup"], Value::Null);
}
