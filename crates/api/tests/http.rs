//! HTTP-level tests of the router. No network or database: dependencies are fakes and the
//! built-in provider catalog.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router, catalog};
use ah_application::accounts::AccountService;
use ah_application::auth::{AuthService, AuthSettings};
use ah_application::domain::{
    AccountOwnership, ExternalAccountId, GamingAccount, ProviderId, SessionPolicy, UserId,
};
use ah_application::linking::LinkingService;
use ah_application::persistence::{
    GamingAccountRepository, ProviderConfigOverrides, ProviderConfigRepository, RepositoryError,
};
use ah_application::progress::ProgressQueries;
use ah_application::provider_config::{InstanceSettingSource, ProviderSettingsService};
use ah_application::provider_sdk::model::{
    AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkRequest, LinkResponse,
    LinkedAccount, ProviderGameRef, ProviderGameSummary, ProviderHealth, ProviderHealthStatus,
    ProviderProfile,
};
use ah_application::provider_sdk::{GamingProvider, ProviderDescriptor, ProviderError};
use ah_application::secrets::{CredentialVault, SecretCipher};
use ah_application::sync::SyncService;
use ah_application::system::{HealthProbe, ProbeError, SystemStatusService};
use ah_application::testing::{
    InMemoryAccounts, InMemoryAuditLog, InMemoryLinkAttempts, InMemoryProgress, InMemorySessions,
    InMemorySyncJobs, InMemorySyncRuns, InMemoryUsers, PlainHasher, SequentialTokens,
    UnconfiguredCipher, VisibleCipher,
};
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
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

/// Provider overrides kept in memory, or a failing database.
struct Overrides {
    available: bool,
    stored: Mutex<Vec<ProviderConfigOverrides>>,
}

#[async_trait]
impl ProviderConfigRepository for Overrides {
    async fn get(
        &self,
        provider: &ProviderId,
    ) -> Result<Option<ProviderConfigOverrides>, RepositoryError> {
        let stored = self.list().await?;
        Ok(stored
            .into_iter()
            .find(|overrides| &overrides.provider == provider))
    }
    async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError> {
        if self.available {
            Ok(self.stored.lock().unwrap().clone())
        } else {
            Err(RepositoryError::Unavailable("database down".into()))
        }
    }
    async fn upsert(&self, overrides: &ProviderConfigOverrides) -> Result<(), RepositoryError> {
        let mut stored = self.stored.lock().unwrap();
        stored.retain(|other| other.provider != overrides.provider);
        stored.push(overrides.clone());
        Ok(())
    }
}

/// Instance settings: the Steam and RetroAchievements keys, when asked for.
struct Settings {
    steam_key: bool,
    retro_key: bool,
}

impl InstanceSettingSource for Settings {
    fn get(&self, key: &str) -> Option<SecretString> {
        match key {
            "STEAM_WEB_API_KEY" if self.steam_key => {
                Some(SecretString::from("steam-secret-value".to_owned()))
            }
            "RA_WEB_API_KEY" if self.retro_key => {
                Some(SecretString::from("retro-secret-value".to_owned()))
            }
            _ => None,
        }
    }
}

struct Setup {
    healthy: bool,
    database_for_overrides: bool,
    steam_key: bool,
    retro_key: bool,
    /// An encryption key is configured, so users' own keys can be stored.
    encryption: bool,
    registration_open: bool,
    trust_forwarded_for: bool,
    public_url: bool,
}

/// RetroAchievements' descriptor with a simulated lookup by username: `ghost` does not exist,
/// the key `bad` is rejected, anything else is a public profile.
struct FakeRetro(ProviderDescriptor);

#[async_trait]
impl GamingProvider for FakeRetro {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.0
    }
    async fn health_check(&self) -> ProviderHealth {
        ProviderHealth {
            status: ProviderHealthStatus::Operational,
            detail: None,
            checked_at: chrono::Utc::now(),
        }
    }
    async fn begin_link(&self, _: LinkRequest) -> Result<LinkChallenge, ProviderError> {
        Ok(LinkChallenge::Input {
            fields: self.0.link_form.clone(),
        })
    }
    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError> {
        let LinkResponse::Input { values } = response else {
            return Err(ProviderError::Unauthorized);
        };
        let username = values["username"].expose_secret().trim().to_owned();
        let key = values.get("api_key").cloned();
        if username == "ghost" {
            return Err(ProviderError::NotFound);
        }
        if key.as_ref().is_some_and(|key| key.expose_secret() == "bad") {
            return Err(ProviderError::Unauthorized);
        }
        Ok(LinkedAccount {
            external_id: ExternalAccountId::new("01JABCDEFGHJKMNPQRSTVWXYZ0").unwrap(),
            display_name: ah_application::domain::Field::Available(username),
            avatar_url: ah_application::domain::Field::Unavailable,
            profile_url: ah_application::domain::Field::Unavailable,
            ownership: AccountOwnership::PublicProfile,
            credential: key,
        })
    }
    async fn fetch_profile(&self, _: &AccountContext) -> Result<ProviderProfile, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn fetch_library(
        &self,
        _: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn fetch_game_achievements(
        &self,
        _: &AccountContext,
        _: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError> {
        Err(ProviderError::NotFound)
    }
}

/// Steam's descriptor with a simulated sign-in: the callback is valid when `openid.sig=ok`.
struct FakeSteam(ProviderDescriptor);

#[async_trait]
impl GamingProvider for FakeSteam {
    fn descriptor(&self) -> &ProviderDescriptor {
        &self.0
    }
    async fn health_check(&self) -> ProviderHealth {
        ProviderHealth {
            status: ProviderHealthStatus::Operational,
            detail: None,
            checked_at: chrono::Utc::now(),
        }
    }
    async fn begin_link(&self, request: LinkRequest) -> Result<LinkChallenge, ProviderError> {
        let mut return_to = request.callback_url.clone();
        return_to
            .query_pairs_mut()
            .append_pair("state", &request.state);
        let mut url = url::Url::parse("https://steamcommunity.com/openid/login").unwrap();
        url.query_pairs_mut()
            .append_pair("openid.return_to", return_to.as_str());
        Ok(LinkChallenge::Redirect { url })
    }
    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError> {
        let LinkResponse::Callback { request, query } = response else {
            return Err(ProviderError::Unauthorized);
        };
        let param = |name: &str| {
            query
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, v)| v.as_str())
        };
        if param("state") != Some(request.state.as_str()) || param("openid.sig") != Some("ok") {
            return Err(ProviderError::Unauthorized);
        }
        Ok(LinkedAccount {
            external_id: ExternalAccountId::new("76561198000000042").unwrap(),
            display_name: ah_application::domain::Field::Available("Pixel Pilgrim".into()),
            avatar_url: ah_application::domain::Field::Unavailable,
            profile_url: ah_application::domain::Field::Unavailable,
            ownership: AccountOwnership::Verified,
            credential: None,
        })
    }
    async fn fetch_profile(&self, _: &AccountContext) -> Result<ProviderProfile, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn fetch_library(
        &self,
        _: &AccountContext,
    ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
        Err(ProviderError::NotFound)
    }
    async fn fetch_game_achievements(
        &self,
        _: &AccountContext,
        _: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError> {
        Err(ProviderError::NotFound)
    }
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            healthy: true,
            database_for_overrides: true,
            steam_key: false,
            retro_key: false,
            encryption: false,
            registration_open: false,
            trust_forwarded_for: false,
            public_url: true,
        }
    }
}

/// The in-memory stores behind a test router.
struct Stores {
    accounts: Arc<InMemoryAccounts>,
    audit: Arc<InMemoryAuditLog>,
    progress: Arc<InMemoryProgress>,
}

fn build(setup: Setup, config: &HttpConfig) -> Router {
    build_with_stores(setup, config).0
}

fn build_with_stores(setup: Setup, config: &HttpConfig) -> (Router, Stores) {
    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(StaticProbe {
        healthy: setup.healthy,
    })];
    // The real Steam descriptor with a simulated sign-in: no network.
    let steam = Arc::new(FakeSteam(ah_provider_steam::descriptor()));
    // The real RetroAchievements descriptor with a simulated lookup: no network.
    let retroachievements = Arc::new(FakeRetro(ah_provider_retroachievements::descriptor()));
    let providers =
        Arc::new(catalog::provider_registry(steam, retroachievements).expect("catalog is valid"));
    let provider_settings = Arc::new(ProviderSettingsService::new(
        providers.clone(),
        Arc::new(Overrides {
            available: setup.database_for_overrides,
            stored: Mutex::default(),
        }),
        Arc::new(Settings {
            steam_key: setup.steam_key,
            retro_key: setup.retro_key,
        }),
    ));
    let accounts = Arc::new(InMemoryAccounts::default());
    let audit = Arc::new(InMemoryAuditLog::default());
    let auth = AuthService::new(
        Arc::new(InMemoryUsers::default()),
        Arc::new(InMemorySessions::default()),
        Arc::new(PlainHasher::default()),
        Arc::new(SequentialTokens::default()),
        audit.clone(),
        AuthSettings {
            registration_open: setup.registration_open,
            session_policy: SessionPolicy::DEFAULT,
        },
    );
    let linking = LinkingService::new(
        providers.clone(),
        provider_settings.clone(),
        accounts.clone(),
        Arc::new(InMemoryLinkAttempts::default()),
        Arc::new(CredentialVault::new(
            if setup.encryption {
                Arc::new(VisibleCipher) as Arc<dyn SecretCipher>
            } else {
                Arc::new(UnconfiguredCipher)
            },
            accounts.clone(),
        )),
        Arc::new(SequentialTokens::default()),
        audit.clone(),
        setup
            .public_url
            .then(|| url::Url::parse("http://localhost:3000").unwrap()),
    );
    let progress = Arc::new(InMemoryProgress::default());
    let queries = ProgressQueries::new(providers.clone(), accounts.clone(), progress.clone())
        .with_collections(Arc::new(twin_pack()));
    let sync = SyncService::new(
        providers.clone(),
        provider_settings.clone(),
        accounts.clone(),
        Arc::new(InMemorySyncJobs::default()),
        Arc::new(InMemorySyncRuns::default()),
        Arc::new(tokio::sync::Notify::new()),
    );
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, Duration::from_secs(1))),
        providers,
        provider_settings,
        linking: Arc::new(linking),
        sync: Arc::new(sync),
        progress: Arc::new(queries),
        auth: Arc::new(auth),
        accounts: Arc::new(AccountService::new(accounts.clone(), audit.clone())),
        audit: audit.clone(),
        trust_forwarded_for: setup.trust_forwarded_for,
    };
    (
        build_router(state, config),
        Stores {
            accounts,
            audit,
            progress,
        },
    )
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
    for path in [
        "/api/v1/auth/status",
        "/api/v1/auth/register",
        "/api/v1/auth/login",
        "/api/v1/auth/logout",
        "/api/v1/me",
        "/api/v1/me/accounts",
        "/api/v1/me/accounts/{id}",
        "/api/v1/admin/providers/{id}/config",
        "/api/v1/admin/audit-log",
    ] {
        assert!(body["paths"][path].is_object(), "{path}");
    }
    assert_eq!(
        body["components"]["securitySchemes"]["session"]["scheme"],
        "bearer"
    );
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
    let available: Vec<_> = providers
        .iter()
        .filter(|p| p["status"] == "available")
        .map(|p| p["id"].clone())
        .collect();
    assert_eq!(
        available,
        [json!("steam")],
        "only verified integrations are available"
    );
}

#[tokio::test]
async fn describes_integrations_with_their_capabilities() {
    let (status, _, steam) = send(app(true), get("/api/v1/providers/steam")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(steam["name"], "Steam");
    // Verified against the live Steam Web API in Milestone 3.
    assert_eq!(steam["status"], "available");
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
    assert_eq!(ra["status"], "in_development");
    assert_eq!(ra["auth_methods"], serde_json::json!(["public_profile"]));
    assert_eq!(
        ra["metrics"],
        serde_json::json!([
            { "kind": "retroachievements:points", "label": "Points" },
            { "kind": "retroachievements:softcore-points", "label": "Softcore points" },
            { "kind": "retroachievements:retropoints", "label": "RetroPoints" }
        ])
    );
    assert_eq!(ra["setup"]["linkable"], false, "needs RA_WEB_API_KEY");
    assert_eq!(ra["setup"]["link_method"], "form");
    assert_eq!(
        ra["setup"]["link_form"],
        json!([{
            "name": "username",
            "label": "RetroAchievements username",
            "description": "Your profile must be public; AchievementHub only reads it.",
            "secret": false,
            "required": true
        }]),
        "no input for a personal key while the instance cannot encrypt it"
    );
    assert_eq!(steam["setup"]["link_method"], "redirect");
    assert_eq!(steam["setup"]["link_form"], json!([]));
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
        json!({
            "enabled": true,
            "configured": false,
            "missing_settings": ["STEAM_WEB_API_KEY"],
            "linkable": false,
            "link_method": "redirect",
            "link_form": []
        })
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
        json!({
            "enabled": true,
            "configured": true,
            "missing_settings": [],
            "linkable": true,
            "link_method": "redirect",
            "link_form": []
        })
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

// --- Accounts and sessions ---------------------------------------------------------------

const PASSWORD: &str = "correct horse battery";

fn json_request(method: Method, uri: &str, body: &Value, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder
        .body(Body::from(body.to_string()))
        .expect("valid request")
}

fn authorized(method: Method, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("valid request")
}

/// Registers an account and returns its session token and the response body.
async fn register(app: &Router, email: &str) -> (String, Value) {
    let (status, _, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/auth/register",
            &json!({ "email": email, "display_name": "Player One", "password": PASSWORD }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (body["token"].as_str().expect("token").to_owned(), body)
}

fn open_registration() -> Setup {
    Setup {
        registration_open: true,
        ..Setup::default()
    }
}

#[tokio::test]
async fn the_first_user_registers_as_administrator() {
    let app = app(true);
    let (_, _, status) = send(app.clone(), get("/api/v1/auth/status")).await;
    assert_eq!(
        status,
        json!({ "setup_required": true, "registration_open": true })
    );

    let (token, body) = register(&app, "admin@example.org").await;
    assert_eq!(body["user"]["role"], "admin");
    assert_eq!(body["user"]["email"], "admin@example.org");
    assert!(body["expires_at"].is_string());
    assert!(body["absolute_expires_at"].as_str() > body["expires_at"].as_str());
    assert!(body["user"].get("password").is_none());

    let (status, headers, me) =
        send(app.clone(), authorized(Method::GET, "/api/v1/me", &token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["display_name"], "Player One");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");

    let (_, _, status) = send(app.clone(), get("/api/v1/auth/status")).await;
    assert_eq!(
        status,
        json!({ "setup_required": false, "registration_open": false })
    );
    let (status, _, body) = send(
        app,
        json_request(
            Method::POST,
            "/api/v1/auth/register",
            &json!({ "email": "second@example.org", "display_name": "Two", "password": PASSWORD }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body["type"],
        "urn:achievementhub:problem:registration-closed"
    );
}

#[tokio::test]
async fn sign_in_failures_do_not_reveal_registered_emails() {
    let app = app(true);
    register(&app, "admin@example.org").await;

    let attempt = |email: &str, password: &str| {
        json_request(
            Method::POST,
            "/api/v1/auth/login",
            &json!({ "email": email, "password": password }),
            None,
        )
    };
    let (wrong_status, _, wrong_password) = send(
        app.clone(),
        attempt("admin@example.org", "wrong password!!"),
    )
    .await;
    let (unknown_status, _, unknown_email) = send(
        app.clone(),
        attempt("nobody@example.org", "wrong password!!"),
    )
    .await;
    assert_eq!(wrong_status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown_status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_password, unknown_email);

    let (status, _, body) = send(app, attempt("ADMIN@example.org", PASSWORD)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["token"], "token-1");
}

#[tokio::test]
async fn invalid_requests_list_the_invalid_fields_without_echoing_values() {
    let app = app(true);
    let (status, headers, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/auth/register",
            &json!({ "email": "not-an-email", "display_name": "", "password": PASSWORD }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(body["type"], "urn:achievementhub:problem:validation-failed");
    assert!(body["errors"]["email"].is_array());
    assert!(body["errors"]["display_name"].is_array());
    assert!(!body.to_string().contains(PASSWORD));

    let (status, _, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/auth/register",
            &json!({ "email": "a@example.org", "display_name": "A", "password": "too short" }),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["errors"]["password"][0],
        "the password must contain at least 12 characters"
    );

    let malformed = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"email": "a@example.org", "password": 123456789012}"#,
        ))
        .unwrap();
    let (status, _, body) = send(app.clone(), malformed).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["type"], "urn:achievementhub:problem:malformed-request");
    assert!(!body.to_string().contains("123456789012"));

    let not_json = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/auth/login")
        .body(Body::from("email=a"))
        .unwrap();
    let (status, _, _) = send(app.clone(), not_json).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let huge = json!({ "email": "a@example.org", "password": "x".repeat(100_000) });
    let (status, _, _) = send(
        app,
        json_request(Method::POST, "/api/v1/auth/login", &huge, None),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn authenticated_endpoints_require_a_valid_session() {
    let app = app(true);
    let (status, headers, body) = send(app.clone(), get("/api/v1/me")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(body["type"], "urn:achievementhub:problem:unauthenticated");

    let (status, _, _) = send(app, authorized(Method::GET, "/api/v1/me", "forged")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_ends_the_session() {
    let (app, stores) = build_with_stores(Setup::default(), &HttpConfig::default());
    let (token, _) = register(&app, "admin@example.org").await;

    let (status, _, _) = send(
        app.clone(),
        authorized(Method::POST, "/api/v1/auth/logout", &token),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = send(app, authorized(Method::GET, "/api/v1/me", &token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        stores.audit.actions(),
        vec!["user.registered", "auth.logged_out"]
    );
}

#[tokio::test]
async fn repeated_failed_sign_ins_are_throttled() {
    let app = app(true);
    register(&app, "admin@example.org").await;
    let wrong = json!({ "email": "admin@example.org", "password": "wrong password!!" });
    for _ in 0..5 {
        let (status, _, _) = send(
            app.clone(),
            json_request(Method::POST, "/api/v1/auth/login", &wrong, None),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let right = json!({ "email": "admin@example.org", "password": PASSWORD });
    let (status, headers, body) = send(
        app,
        json_request(Method::POST, "/api/v1/auth/login", &right, None),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["type"], "urn:achievementhub:problem:too-many-requests");
    let retry_after: u64 = headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=15 * 60).contains(&retry_after));
}

#[tokio::test]
async fn the_client_address_is_taken_from_a_trusted_proxy_only() {
    for trusted in [false, true] {
        let (app, stores) = build_with_stores(
            Setup {
                trust_forwarded_for: trusted,
                ..Setup::default()
            },
            &HttpConfig::default(),
        );
        let mut request = json_request(
            Method::POST,
            "/api/v1/auth/login",
            &json!({ "email": "x@example.org", "password": "wrong password!!" }),
            None,
        );
        request.headers_mut().insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.1, 203.0.113.9"),
        );
        send(app, request).await;
        let ip = stores.audit.0.lock().unwrap()[0].ip.clone();
        assert_eq!(ip.as_deref(), trusted.then_some("203.0.113.9"));
    }
}

#[tokio::test]
async fn users_see_and_unlink_only_their_own_gaming_accounts() {
    let (app, stores) = build_with_stores(open_registration(), &HttpConfig::default());
    let (alice, body) = register(&app, "alice@example.org").await;
    let (bob, _) = register(&app, "bob@example.org").await;
    let alice_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();

    let account = GamingAccount::link(
        UserId::from_uuid(alice_id),
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561197960287930").unwrap(),
        AccountOwnership::Verified,
        chrono::Utc::now(),
    );
    stores.accounts.insert(&account).await.unwrap();
    let uri = format!("/api/v1/me/accounts/{}", account.id);

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &alice),
    )
    .await;
    assert_eq!(listed["accounts"][0]["external_id"], "76561197960287930");
    assert_eq!(listed["accounts"][0]["ownership"], "verified");
    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &bob),
    )
    .await;
    assert_eq!(listed["accounts"], json!([]));

    let (status, _, _) = send(app.clone(), authorized(Method::DELETE, &uri, &bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(
        app.clone(),
        authorized(Method::DELETE, "/api/v1/me/accounts/not-a-uuid", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = send(app.clone(), authorized(Method::DELETE, &uri, &alice)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(stores.accounts.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn only_the_administrator_configures_providers() {
    let (app, stores) = build_with_stores(open_registration(), &HttpConfig::default());
    let (admin, _) = register(&app, "admin@example.org").await;
    let (member, body) = register(&app, "member@example.org").await;
    assert_eq!(body["user"]["role"], "member");
    let uri = "/api/v1/admin/providers/steam/config";
    let change = json!({ "enabled": false, "sync_interval_minutes": 30, "rate_limit": null });

    let (status, _, body) = send(
        app.clone(),
        json_request(Method::PUT, uri, &change, Some(&member)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["type"], "urn:achievementhub:problem:forbidden");
    let (status, _, _) = send(app.clone(), json_request(Method::PUT, uri, &change, None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, body) = send(
        app.clone(),
        json_request(Method::PUT, uri, &change, Some(&admin)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["sync_interval_minutes"], 30);
    assert_eq!(body["rate_limit"]["daily_cap"], 100_000);
    let (_, _, read) = send(app.clone(), authorized(Method::GET, uri, &admin)).await;
    assert_eq!(read, body);

    let event = stores.audit.0.lock().unwrap().last().cloned().unwrap();
    assert_eq!(event.action.as_str(), "provider_config.updated");
    assert_eq!(event.metadata["enabled"], "false");

    let (_, _, log) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/admin/audit-log?limit=2", &admin),
    )
    .await;
    assert_eq!(log["events"][0]["action"], "provider_config.updated");
    assert_eq!(log["events"].as_array().unwrap().len(), 2);
    let (status, _, _) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/admin/audit-log", &member),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn provider_settings_are_never_looser_than_the_provider_allows() {
    let app = app(true);
    let (admin, _) = register(&app, "admin@example.org").await;
    let put = |uri: &str, body: Value| json_request(Method::PUT, uri, &body, Some(&admin));

    let (status, _, body) = send(
        app.clone(),
        put(
            "/api/v1/admin/providers/steam/config",
            json!({ "enabled": true, "sync_interval_minutes": 5 }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["errors"]["sync_interval_minutes"].is_array());

    let (status, _, body) = send(
        app.clone(),
        put(
            "/api/v1/admin/providers/steam/config",
            json!({ "enabled": true, "rate_limit": { "max_requests": 1, "per_seconds": 1 } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["errors"]["rate_limit.daily_cap"].is_array(), "{body}");

    let (status, _, body) = send(
        app.clone(),
        put(
            "/api/v1/admin/providers/steam/config",
            json!({ "enabled": true, "rate_limit": { "max_requests": 0, "per_seconds": 1 } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["errors"]["rate_limit.max_requests"].is_array(),
        "{body}"
    );

    let (status, _, _) = send(
        app.clone(),
        put(
            "/api/v1/admin/providers/playstation/config",
            json!({ "enabled": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _, _) = send(
        app,
        put(
            "/api/v1/admin/providers/sega/config",
            json!({ "enabled": true }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// --- Linking gaming accounts ---------------------------------------------------------------

fn with_steam_key() -> Setup {
    Setup {
        steam_key: true,
        ..Setup::default()
    }
}

/// The `state` the API put in the provider's return URL.
fn state_of(redirect_url: &str) -> String {
    let url = url::Url::parse(redirect_url).unwrap();
    let return_to = url
        .query_pairs()
        .find(|(key, _)| key == "openid.return_to")
        .map(|(_, value)| value.into_owned())
        .expect("the redirect carries a return URL");
    assert!(
        return_to.starts_with("http://localhost:3000/accounts/link/steam/callback?state="),
        "{return_to}"
    );
    url::Url::parse(&return_to)
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == "state")
        .map(|(_, value)| value.into_owned())
        .unwrap()
}

async fn begin_steam_link(app: &Router, token: &str) -> String {
    let (status, _, body) = send(
        app.clone(),
        authorized(Method::POST, "/api/v1/me/accounts/link/steam", token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    state_of(body["redirect_url"].as_str().unwrap())
}

async fn complete_steam_link(app: &Router, token: &str, query: &str) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/me/accounts/link/steam/complete",
            &json!({ "query": query }),
            Some(token),
        ),
    )
    .await;
    (status, body)
}

#[tokio::test]
async fn linking_waits_until_the_instance_is_ready() {
    let app = app(true);
    let (token, _) = register(&app, "admin@example.org").await;
    let (_, _, steam) = send(app.clone(), get("/api/v1/providers/steam")).await;
    assert_eq!(steam["setup"]["linkable"], false);

    let (status, _, body) = send(
        app.clone(),
        authorized(Method::POST, "/api/v1/me/accounts/link/steam", &token),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["type"],
        "urn:achievementhub:problem:provider-not-linkable"
    );
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("STEAM_WEB_API_KEY")
    );

    let (status, _, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/me/accounts/link/retroachievements/form",
            &json!({ "values": { "username": "PixelPilgrim" } }),
            Some(&token),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["detail"].as_str().unwrap().contains("RA_WEB_API_KEY"));

    let without_url = build(
        Setup {
            public_url: false,
            ..with_steam_key()
        },
        &HttpConfig::default(),
    );
    let (_, _, steam) = send(without_url, get("/api/v1/providers/steam")).await;
    assert_eq!(steam["setup"]["missing_settings"], json!(["AH_PUBLIC_URL"]));
    assert_eq!(steam["setup"]["linkable"], false);
}

#[tokio::test]
async fn links_a_steam_account_through_its_sign_in_page() {
    let (app, stores) = build_with_stores(with_steam_key(), &HttpConfig::default());
    let (token, _) = register(&app, "admin@example.org").await;
    let (_, _, steam) = send(app.clone(), get("/api/v1/providers/steam")).await;
    assert_eq!(steam["setup"]["linkable"], true);

    let state = begin_steam_link(&app, &token).await;
    let query = format!("state={state}&openid.mode=id_res&openid.sig=ok");
    let (status, account) = complete_steam_link(&app, &token, &query).await;
    assert_eq!(status, StatusCode::CREATED, "{account}");
    assert_eq!(account["provider"], "steam");
    assert_eq!(account["external_id"], "76561198000000042");
    assert_eq!(account["display_name"], "Pixel Pilgrim");
    assert_eq!(account["ownership"], "verified");

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &token),
    )
    .await;
    assert_eq!(listed["accounts"].as_array().unwrap().len(), 1);

    let (status, body) = complete_steam_link(&app, &token, &query).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a link request is single use"
    );
    assert_eq!(body["type"], "urn:achievementhub:problem:link-expired");

    let state = begin_steam_link(&app, &token).await;
    let (status, again) =
        complete_steam_link(&app, &token, &format!("state={state}&openid.sig=ok")).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "linking again refreshes the account"
    );
    assert_eq!(again["id"], account["id"]);

    assert_eq!(
        stores.audit.actions(),
        vec![
            "user.registered",
            "gaming_account.linked",
            "gaming_account.link_failed",
            "gaming_account.linked"
        ],
        "the replayed request is recorded too"
    );
}

fn with_retro_key(encryption: bool) -> Setup {
    Setup {
        retro_key: true,
        encryption,
        ..Setup::default()
    }
}

async fn link_retro(app: &Router, token: &str, values: Value) -> (StatusCode, Value) {
    let (status, _, body) = send(
        app.clone(),
        json_request(
            Method::POST,
            "/api/v1/me/accounts/link/retroachievements/form",
            &json!({ "values": values }),
            Some(token),
        ),
    )
    .await;
    (status, body)
}

#[tokio::test]
async fn links_a_retroachievements_profile_with_a_form() {
    let (app, stores) = build_with_stores(with_retro_key(false), &HttpConfig::default());
    let (token, _) = register(&app, "admin@example.org").await;
    let (_, _, ra) = send(app.clone(), get("/api/v1/providers/retroachievements")).await;
    assert_eq!(ra["setup"]["linkable"], true, "no public URL needed");

    let (status, account) = link_retro(&app, &token, json!({ "username": "PixelPilgrim" })).await;
    assert_eq!(status, StatusCode::CREATED, "{account}");
    assert_eq!(account["provider"], "retroachievements");
    assert_eq!(account["external_id"], "01JABCDEFGHJKMNPQRSTVWXYZ0");
    assert_eq!(account["ownership"], "public_profile");

    let (status, again) = link_retro(&app, &token, json!({ "username": "PixelPilgrim" })).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "linking again refreshes the account"
    );
    assert_eq!(again["id"], account["id"]);

    let (status, _, body) = send(
        app.clone(),
        authorized(
            Method::POST,
            "/api/v1/me/accounts/link/retroachievements",
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "no sign-in page to send to");
    assert!(body["detail"].as_str().unwrap().contains("form"));
    assert_eq!(
        stores.audit.actions(),
        vec![
            "user.registered",
            "gaming_account.linked",
            "gaming_account.linked"
        ]
    );
}

#[tokio::test]
async fn explains_why_a_form_link_failed() {
    let app = build(with_retro_key(false), &HttpConfig::default());
    let (token, _) = register(&app, "admin@example.org").await;

    let (status, body) = link_retro(&app, &token, json!({ "username": "ghost" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["type"],
        "urn:achievementhub:problem:link-account-not-found"
    );

    let (status, body) = link_retro(&app, &token, json!({ "username": " " })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["errors"]["values.username"],
        json!(["is required"]),
        "{body}"
    );

    let (status, body) = link_retro(&app, &token, json!({ "password": "hunter2" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        !body.to_string().contains("hunter2"),
        "values are never echoed"
    );

    let (status, body) = link_retro(
        &app,
        &token,
        json!({ "username": "PixelPilgrim", "api_key": "own-secret" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .contains("AH_ENCRYPTION_KEY")
    );
    assert!(!body.to_string().contains("own-secret"));

    let too_long = "x".repeat(513);
    let (status, _) = link_retro(&app, &token, json!({ "username": too_long })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = link_retro(&app, &token, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &token),
    )
    .await;
    assert_eq!(listed["accounts"], json!([]));
}

#[tokio::test]
async fn keeps_a_users_own_key_encrypted_and_never_returns_it() {
    let (app, stores) = build_with_stores(with_retro_key(true), &HttpConfig::default());
    let (token, _) = register(&app, "admin@example.org").await;
    let (_, _, ra) = send(app.clone(), get("/api/v1/providers/retroachievements")).await;
    assert_eq!(ra["setup"]["link_form"][1]["name"], "api_key");
    assert_eq!(ra["setup"]["link_form"][1]["secret"], true);
    assert_eq!(ra["setup"]["link_form"][1]["required"], false);

    let (status, body) = link_retro(
        &app,
        &token,
        json!({ "username": "PixelPilgrim", "api_key": "bad" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["type"],
        "urn:achievementhub:problem:link-credential-rejected"
    );

    let (status, account) = link_retro(
        &app,
        &token,
        json!({ "username": "PixelPilgrim", "api_key": "OwnKey123" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(!account.to_string().contains("OwnKey123"));
    assert_eq!(
        stores.accounts.1.lock().unwrap().len(),
        1,
        "stored encrypted"
    );

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &token),
    )
    .await;
    assert!(!listed.to_string().contains("OwnKey123"));

    let (status, _) = link_retro(&app, &token, json!({ "username": "PixelPilgrim" })).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        stores.accounts.1.lock().unwrap().is_empty(),
        "linking again without a key removes the stored one"
    );
}

#[tokio::test]
async fn forged_answers_and_foreign_requests_are_refused() {
    let (app, stores) = build_with_stores(
        Setup {
            registration_open: true,
            ..with_steam_key()
        },
        &HttpConfig::default(),
    );
    let (alice, _) = register(&app, "alice@example.org").await;
    let (mallory, _) = register(&app, "mallory@example.org").await;

    let state = begin_steam_link(&app, &alice).await;
    let (status, body) =
        complete_steam_link(&app, &alice, &format!("state={state}&openid.sig=forged")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["type"], "urn:achievementhub:problem:link-rejected");

    // Mallory's own link request, completed in Alice's session, is not found.
    let state = begin_steam_link(&app, &mallory).await;
    let (status, _) =
        complete_steam_link(&app, &alice, &format!("state={state}&openid.sig=ok")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(stores.accounts.0.lock().unwrap().is_empty());
    assert_eq!(
        stores
            .audit
            .actions()
            .iter()
            .filter(|a| **a == "gaming_account.link_failed")
            .count(),
        2
    );

    let (status, _, _) = send(
        app,
        json_request(
            Method::POST,
            "/api/v1/me/accounts/link/steam/complete",
            &json!({ "query": "" }),
            Some(&alice),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

// --- Synchronization -------------------------------------------------------------------------

#[tokio::test]
async fn users_queue_syncs_of_their_own_accounts() {
    let (app, stores) = build_with_stores(
        Setup {
            registration_open: true,
            ..with_steam_key()
        },
        &HttpConfig::default(),
    );
    let (alice, body) = register(&app, "alice@example.org").await;
    let (bob, _) = register(&app, "bob@example.org").await;
    let alice_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();
    let account = GamingAccount::link(
        UserId::from_uuid(alice_id),
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561198000000042").unwrap(),
        AccountOwnership::Verified,
        chrono::Utc::now(),
    );
    stores.accounts.insert(&account).await.unwrap();
    let uri = format!("/api/v1/me/accounts/{}/sync", account.id);

    let (status, _, job) = send(app.clone(), authorized(Method::POST, &uri, &alice)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["status"], "queued");
    assert_eq!(job["trigger"], "manual");
    let (status, _, again) = send(app.clone(), authorized(Method::POST, &uri, &alice)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        again["run_after"], job["run_after"],
        "the second click joins the same job"
    );

    let (status, _, _) = send(app.clone(), authorized(Method::POST, &uri, &bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "someone else's account");

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/accounts", &alice),
    )
    .await;
    assert_eq!(listed["accounts"][0]["sync"]["job"]["status"], "queued");
    assert_eq!(listed["accounts"][0]["sync"]["last_run"], Value::Null);

    let runs_uri = format!("/api/v1/me/accounts/{}/sync-runs?limit=5", account.id);
    let (status, _, runs) = send(app.clone(), authorized(Method::GET, &runs_uri, &alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(runs["runs"], json!([]));
    let (status, _, _) = send(
        app,
        authorized(
            Method::GET,
            &format!("/api/v1/me/accounts/{}/sync-runs?limit=500", account.id),
            &alice,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn accounts_of_unconfigured_providers_are_not_synced() {
    let (app, stores) = build_with_stores(Setup::default(), &HttpConfig::default());
    let (token, body) = register(&app, "admin@example.org").await;
    let user_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();
    let account = GamingAccount::link(
        UserId::from_uuid(user_id),
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561198000000042").unwrap(),
        AccountOwnership::Verified,
        chrono::Utc::now(),
    );
    stores.accounts.insert(&account).await.unwrap();
    let (status, _, body) = send(
        app,
        authorized(
            Method::POST,
            &format!("/api/v1/me/accounts/{}/sync", account.id),
            &token,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["type"], "urn:achievementhub:problem:not-syncable");
}

// --- Synchronized games ------------------------------------------------------------------------

/// A collection mapping for the test game `30`: A0-A1 and A2-A3 are two games, the rest is
/// unassigned.
fn twin_pack() -> ah_application::collections::CollectionCatalog {
    use ah_application::domain::{
        CollectionGame, CollectionMapping, ExternalAchievementId, ExternalGameId, MappingStatus,
    };
    let ids = |values: &[&str]| {
        values
            .iter()
            .map(|value| ExternalAchievementId::new(*value).unwrap())
            .collect()
    };
    ah_application::collections::CollectionCatalog::new(vec![CollectionMapping {
        id: "twin-pack".into(),
        version: "1.0.0".into(),
        status: MappingStatus::Draft,
        provider: ProviderId::new("steam").unwrap(),
        provider_game_id: ExternalGameId::new("30").unwrap(),
        title: "Twin Pack".into(),
        games: vec![
            CollectionGame {
                key: "first".into(),
                title: "First".into(),
                achievements: ids(&["A0", "A1"]),
            },
            CollectionGame {
                key: "second".into(),
                title: "Second".into(),
                achievements: ids(&["A2", "A3"]),
            },
        ],
    }])
    .unwrap()
}

async fn store_game(
    stores: &Stores,
    account: &GamingAccount,
    id: &str,
    title: &str,
    achievements: u32,
    unlocked: u32,
    minutes: u64,
) {
    use ah_application::domain::{ExternalAchievementId, ExternalGameId, Field, UnlockVariant};
    use ah_application::persistence::{GameSnapshot, ProgressRepository};
    use ah_application::provider_sdk::model::{ProviderAchievement, ProviderUnlock};

    let game = ProviderGameSummary {
        game: ProviderGameRef {
            external_id: ExternalGameId::new(id).unwrap(),
        },
        title: title.into(),
        platform: Field::Available("PC".into()),
        icon_url: Field::Unavailable,
        cover_url: Field::Unavailable,
        playtime_minutes: Field::Available(minutes),
        last_played_at: Field::Unavailable,
        achievements_total: Field::Unavailable,
        achievements_unlocked: Field::Unavailable,
        completion_award: Field::Unsupported,
    };
    let snapshot = GameAchievementsSnapshot {
        game: game.game.clone(),
        achievements: (0..achievements)
            .map(|n| ProviderAchievement {
                id: ExternalAchievementId::new(format!("A{n}")).unwrap(),
                name: Field::Available(format!("A{n}")),
                description: Field::Unavailable,
                icon_url: Field::Unavailable,
                locked_icon_url: Field::Unavailable,
                is_secret: Field::Available(false),
                score: Field::Unsupported,
                trophy_grade: Field::Unsupported,
                category: Field::Unavailable,
                global_unlock_rate: Field::Unavailable,
                display_order: Field::Available(n),
                metadata: serde_json::json!({}),
            })
            .collect(),
        unlocks: (0..unlocked)
            .map(|n| ProviderUnlock {
                achievement: ExternalAchievementId::new(format!("A{n}")).unwrap(),
                variant: UnlockVariant::Standard,
                unlocked_at: Field::Unavailable,
            })
            .collect(),
        playtime_minutes: Field::Unsupported,
    };
    stores
        .progress
        .store_game_snapshot(GameSnapshot {
            account_id: account.id,
            provider: &account.provider,
            game: &game,
            achievements: &snapshot,
            synced_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn shows_the_synchronized_library_to_its_owner_only() {
    let (app, stores) = build_with_stores(
        Setup {
            registration_open: true,
            ..with_steam_key()
        },
        &HttpConfig::default(),
    );
    let (alice, body) = register(&app, "alice@example.org").await;
    let (bob, _) = register(&app, "bob@example.org").await;

    let (_, _, empty) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/summary", &alice),
    )
    .await;
    assert_eq!(empty["games"], 0);
    assert_eq!(
        empty["completion_percent"],
        Value::Null,
        "no achievements, no percentage"
    );

    let alice_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();
    let account = GamingAccount::link(
        UserId::from_uuid(alice_id),
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561198000000042").unwrap(),
        AccountOwnership::Verified,
        chrono::Utc::now(),
    );
    stores.accounts.insert(&account).await.unwrap();
    store_game(&stores, &account, "10", "Neon Drift", 8, 3, 754).await;
    store_game(&stores, &account, "20", "Lantern Keep", 0, 0, 0).await;

    let (status, _, summary) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/summary", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary["games"], 2);
    assert_eq!(summary["achievements_total"], 8);
    assert_eq!(summary["achievements_unlocked"], 3);
    assert_eq!(summary["completion_percent"], 37.5);
    assert_eq!(summary["playtime_minutes"], 754);

    let (status, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/games?sort=completion", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let games = listed["games"].as_array().unwrap();
    assert_eq!(games[0]["title"], "Neon Drift");
    assert_eq!(
        games[0]["completion_percent"],
        json!({ "status": "available", "value": 37.5 })
    );
    assert_eq!(
        games[1]["completion_percent"],
        json!({ "status": "unavailable" })
    );
    assert_eq!(
        (
            &games[0]["hardcore_unlocked"],
            &games[0]["completion_award"]
        ),
        (
            &json!({ "status": "unsupported" }),
            &json!({ "status": "unsupported" })
        ),
        "Steam has no hardcore mode and no awards"
    );

    let detail_uri = format!(
        "/api/v1/me/accounts/{}/games/{}",
        games[0]["account_id"].as_str().unwrap(),
        games[0]["provider_game_id"].as_str().unwrap()
    );
    let (status, _, detail) = send(app.clone(), authorized(Method::GET, &detail_uri, &alice)).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["game"]["title"], "Neon Drift");

    let (status, _, _) = send(app.clone(), authorized(Method::GET, &detail_uri, &bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "someone else's game");
    let (_, _, theirs) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/games", &bob),
    )
    .await;
    assert_eq!(theirs["games"], json!([]));

    let (status, _, _) = send(
        app,
        authorized(Method::GET, "/api/v1/me/games?sort=random", &alice),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn splits_a_collection_on_its_game_page() {
    let (app, stores) = build_with_stores(
        Setup {
            registration_open: true,
            ..with_steam_key()
        },
        &HttpConfig::default(),
    );
    let (alice, body) = register(&app, "alice@example.org").await;
    let alice_id: uuid::Uuid = body["user"]["id"].as_str().unwrap().parse().unwrap();
    let account = GamingAccount::link(
        UserId::from_uuid(alice_id),
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new("76561198000000042").unwrap(),
        AccountOwnership::Verified,
        chrono::Utc::now(),
    );
    stores.accounts.insert(&account).await.unwrap();
    store_game(&stores, &account, "30", "Twin Pack", 5, 3, 120).await;

    let (_, _, listed) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/games", &alice),
    )
    .await;
    let games = listed["games"].as_array().unwrap();
    assert_eq!(
        games.len(),
        1,
        "the list shows the collection as the provider does"
    );
    assert_eq!(games[0]["title"], "Twin Pack");
    assert_eq!(
        games[0]["achievements_total"],
        json!({ "status": "available", "value": 5 })
    );
    assert_eq!(
        games[0]["collection"],
        json!({
            "mapping_id": "twin-pack",
            "mapping_version": "1.0.0",
            "status": "draft",
            "games": 2
        })
    );

    let (_, _, summary) = send(
        app.clone(),
        authorized(Method::GET, "/api/v1/me/summary", &alice),
    )
    .await;
    assert_eq!(summary["games"], 1, "a collection counts as one game");

    let detail_uri = format!(
        "/api/v1/me/accounts/{}/games/{}",
        games[0]["account_id"].as_str().unwrap(),
        games[0]["provider_game_id"].as_str().unwrap()
    );
    let (status, _, detail) = send(app, authorized(Method::GET, &detail_uri, &alice)).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["game"]["title"], "Twin Pack");
    let parts: Vec<_> = detail["collection"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["key"].as_str().unwrap())
        .collect();
    assert_eq!(parts, ["first", "second", "other"]);
    let achievement_parts: Vec<_> = detail["achievements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|achievement| achievement["part"].as_str().unwrap())
        .collect();
    assert_eq!(
        achievement_parts,
        ["first", "first", "second", "second", "other"]
    );
}
