//! The Steam adapter against a local fake of the Steam Web API and Steam OpenID. No test calls
//! the real Steam, except `live_smoke_test`, which runs only with a developer's own key.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ah_domain::{AccountOwnership, Field, ProviderId, UnlockVariant};
use ah_provider_sdk::contract::check_achievements_snapshot;
use ah_provider_sdk::model::{
    AccountContext, ExternalAccountId, ExternalGameId, LinkChallenge, LinkRequest, LinkResponse,
    ProviderGameRef, ProviderHealthStatus,
};
use ah_provider_sdk::{GamingProvider, ProviderError};
use ah_provider_steam::{SteamConfig, SteamProvider, descriptor};
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use chrono::Utc;
use secrecy::SecretString;
use url::Url;

const KEY: &str = "test-key-0123456789";
const STEAM_ID: &str = "76561198000000042";
const PRIVATE_ID: &str = "76561198000000043";
const VALID_SIGNATURE: &str = "valid-signature";

type Params = Query<HashMap<String, String>>;

/// Requests received by the fake server, as `path?query`.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn paths(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

fn json(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn forbidden_key() -> Response {
    (
        StatusCode::FORBIDDEN,
        "<html><head><title>Forbidden</title></head><body><h1>Forbidden</h1>Access is denied. \
         Retrying will not help. Please verify your <pre>key=</pre> parameter.</body></html>",
    )
        .into_response()
}

async fn record(State(log): State<Log>, uri: Uri, Query(params): Params) -> Response {
    log.0.lock().unwrap().push(uri.to_string());
    let path = uri.path();
    let needs_key =
        !path.contains("GetGlobalAchievementPercentages") && !path.contains("GetServerInfo");
    if needs_key && params.get("key").map(String::as_str) != Some(KEY) {
        return forbidden_key();
    }
    let param = |name: &str| params.get(name).map(String::as_str).unwrap_or_default();

    match path {
        "/ISteamUser/GetPlayerSummaries/v2/" if param("steamids") == STEAM_ID => json(
            StatusCode::OK,
            include_str!("fixtures/player_summaries.json"),
        ),
        "/ISteamUser/GetPlayerSummaries/v2/" => {
            json(StatusCode::OK, r#"{"response":{"players":[]}}"#)
        }
        "/IPlayerService/GetOwnedGames/v1/" if param("steamid") == PRIVATE_ID => json(
            StatusCode::OK,
            include_str!("fixtures/owned_games_private.json"),
        ),
        "/IPlayerService/GetOwnedGames/v1/" => {
            json(StatusCode::OK, include_str!("fixtures/owned_games.json"))
        }
        "/ISteamUserStats/GetSchemaForGame/v2/" if param("appid") == "100010" => {
            json(StatusCode::OK, include_str!("fixtures/schema_100010.json"))
        }
        "/ISteamUserStats/GetSchemaForGame/v2/" => json(StatusCode::OK, r#"{"game":{}}"#),
        "/ISteamUserStats/GetPlayerAchievements/v1/" if param("steamid") == PRIVATE_ID => json(
            StatusCode::FORBIDDEN,
            include_str!("fixtures/player_achievements_private.json"),
        ),
        "/ISteamUserStats/GetPlayerAchievements/v1/" if param("appid") == "100010" => json(
            StatusCode::OK,
            include_str!("fixtures/player_achievements_100010.json"),
        ),
        "/ISteamUserStats/GetPlayerAchievements/v1/" => json(
            StatusCode::BAD_REQUEST,
            include_str!("fixtures/player_achievements_no_stats.json"),
        ),
        "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/"
            if param("gameid") == "100010" =>
        {
            json(
                StatusCode::OK,
                include_str!("fixtures/global_percentages_100010.json"),
            )
        }
        "/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/" => {
            json(StatusCode::FORBIDDEN, "{}")
        }
        "/ISteamWebAPIUtil/GetServerInfo/v1/" => json(
            StatusCode::OK,
            r#"{"servertime":1765400000,"servertimestring":"Wed Dec 10 22:13:20 2025"}"#,
        ),
        _ => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// Steam's `check_authentication`: valid only for the expected signature.
async fn check_authentication(State(log): State<Log>, body: String) -> Response {
    log.0.lock().unwrap().push(format!("POST openid {body}"));
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let valid = form.get("openid.mode").map(String::as_str) == Some("check_authentication")
        && form.get("openid.sig").map(String::as_str) == Some(VALID_SIGNATURE);
    format!("ns:http://specs.openid.net/auth/2.0\nis_valid:{valid}\n").into_response()
}

async fn serve(router: Router) -> Url {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Url::parse(&format!("http://{address}/")).unwrap()
}

struct FakeSteam {
    base: Url,
    log: Log,
}

impl FakeSteam {
    async fn start() -> Self {
        let log = Log::default();
        let router = Router::new()
            .route("/openid/login", any(check_authentication))
            .fallback(record)
            .with_state(log.clone());
        Self {
            base: serve(router).await,
            log,
        }
    }

    fn config(&self, key: Option<&str>) -> SteamConfig {
        SteamConfig {
            api_key: key.map(|key| SecretString::from(key.to_owned())),
            web_api_url: self.base.clone(),
            openid_endpoint: self.base.join("openid/login").unwrap(),
        }
    }

    fn provider(&self) -> SteamProvider {
        SteamProvider::new(reqwest::Client::new(), self.config(Some(KEY)))
    }
}

fn account(steam_id: &str) -> AccountContext {
    AccountContext::new(
        ProviderId::new("steam").unwrap(),
        ExternalAccountId::new(steam_id).unwrap(),
    )
    .with_locale(Some("it-IT".into()))
}

fn game(app_id: &str) -> ProviderGameRef {
    ProviderGameRef {
        external_id: ExternalGameId::new(app_id).unwrap(),
    }
}

// --- Data ----------------------------------------------------------------------------------

#[tokio::test]
async fn reads_the_profile() {
    let steam = FakeSteam::start().await;
    let profile = steam
        .provider()
        .fetch_profile(&account(STEAM_ID))
        .await
        .unwrap();
    assert_eq!(profile.external_id.as_str(), STEAM_ID);
    assert_eq!(profile.display_name, "Pixel Pilgrim");
    assert!(
        matches!(profile.avatar_url, Field::Available(ref url) if url.as_str().ends_with("_full.jpg"))
    );
    assert!(profile.score_totals.is_empty(), "Steam has no points");

    let unknown = steam
        .provider()
        .fetch_profile(&account("76561198000000099"))
        .await;
    assert_eq!(unknown.unwrap_err(), ProviderError::NotFound);
}

#[tokio::test]
async fn reads_the_library_without_inventing_values() {
    let steam = FakeSteam::start().await;
    let library = steam
        .provider()
        .fetch_library(&account(STEAM_ID))
        .await
        .unwrap();
    assert_eq!(library.len(), 3);

    let neon = &library[0];
    assert_eq!(neon.game.external_id.as_str(), "100010");
    assert_eq!(neon.title, "Neon Drift");
    assert_eq!(neon.playtime_minutes, Field::Available(754));
    assert!(matches!(&neon.icon_url, Field::Available(url)
        if url.as_str() == "https://media.steampowered.com/steamcommunity/public/images/apps/100010/0a1b2c3d4e5f60718293a4b5c6d7e8f901234567.jpg"));
    assert_eq!(
        neon.last_played_at,
        Field::Available(chrono::DateTime::from_timestamp(1_765_400_000, 0).unwrap())
    );
    assert_eq!(neon.achievements_total, Field::Unavailable);

    let never_played = &library[1];
    assert_eq!(
        never_played.last_played_at,
        Field::Unavailable,
        "0 is not 1970"
    );
    assert_eq!(never_played.icon_url, Field::Unavailable);

    let requests = steam.log.paths();
    assert!(requests[0].contains("include_appinfo=1"));
    assert!(requests[0].contains("include_played_free_games=1"));
}

#[tokio::test]
async fn private_game_details_ask_the_user_to_act() {
    let steam = FakeSteam::start().await;
    let provider = steam.provider();
    let library = provider
        .fetch_library(&account(PRIVATE_ID))
        .await
        .unwrap_err();
    assert_eq!(library, ProviderError::PrivateProfile);
    assert!(library.requires_user_action());

    let achievements = provider
        .fetch_game_achievements(&account(PRIVATE_ID), &game("100010"))
        .await
        .unwrap_err();
    assert_eq!(achievements, ProviderError::PrivateProfile);
}

#[tokio::test]
async fn reads_achievements_with_unlocks_and_rarity() {
    let steam = FakeSteam::start().await;
    let provider = steam.provider();
    let snapshot = provider
        .fetch_game_achievements(&account(STEAM_ID), &game("100010"))
        .await
        .unwrap();

    let violations = check_achievements_snapshot(&descriptor(), &snapshot, Utc::now());
    assert!(violations.is_empty(), "{violations:?}");

    let ids: Vec<_> = snapshot
        .achievements
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(ids, ["FIRST_LAP", "NIGHT_OWL", "SECRET_ROUTE"]);

    let first = &snapshot.achievements[0];
    assert_eq!(first.name, Field::Available("First Lap".into()));
    assert_eq!(first.is_secret, Field::Available(false));
    assert_eq!(first.score, Field::Unsupported);
    assert_eq!(first.display_order, Field::Available(0));
    assert_eq!(
        first.global_unlock_rate.value().map(|rate| rate.value()),
        Some(87.5)
    );
    assert_eq!(
        snapshot.achievements[1]
            .global_unlock_rate
            .value()
            .map(|rate| rate.value()),
        Some(12.25),
        "percentages sent as numbers are read too"
    );

    let secret = &snapshot.achievements[2];
    assert_eq!(secret.is_secret, Field::Available(true));
    assert_eq!(
        secret.description,
        Field::Unavailable,
        "withheld, never guessed"
    );

    assert_eq!(
        snapshot.unlocks.len(),
        2,
        "locked achievements are not unlocks"
    );
    assert_eq!(snapshot.unlocks[0].variant, UnlockVariant::Standard);
    assert!(matches!(
        snapshot.unlocks[0].unlocked_at,
        Field::Available(_)
    ));
    assert_eq!(
        snapshot.unlocks[1].unlocked_at,
        Field::Unavailable,
        "unlocked at an unknown time"
    );

    let requests = steam.log.paths();
    assert!(
        requests
            .iter()
            .all(|path| !path.contains("GetPlayerAchievements") || path.contains("l=italian"))
    );
}

#[tokio::test]
async fn games_without_stats_have_no_achievements_and_cost_one_call() {
    let steam = FakeSteam::start().await;
    let snapshot = steam
        .provider()
        .fetch_game_achievements(&account(STEAM_ID), &game("100020"))
        .await
        .unwrap();
    assert!(snapshot.achievements.is_empty());
    assert!(snapshot.unlocks.is_empty());
    assert_eq!(
        steam.log.paths().len(),
        1,
        "schema and rarity are not requested"
    );
}

#[tokio::test]
async fn reports_health_without_a_key() {
    let steam = FakeSteam::start().await;
    let provider = SteamProvider::new(reqwest::Client::new(), steam.config(None));
    let health = provider.health_check().await;
    assert_eq!(health.status, ProviderHealthStatus::Operational);
}

// --- Errors ------------------------------------------------------------------------------

/// A server that answers every request the same way.
async fn answering(
    status: StatusCode,
    headers: &'static [(&'static str, &'static str)],
    body: &'static str,
) -> SteamProvider {
    let router = Router::new().fallback(move || async move {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, value.parse().unwrap());
        }
        (status, map, body).into_response()
    });
    let base = serve(router).await;
    SteamProvider::new(
        reqwest::Client::new(),
        SteamConfig {
            api_key: Some(SecretString::from(KEY.to_owned())),
            web_api_url: base.clone(),
            openid_endpoint: base.join("openid/login").unwrap(),
        },
    )
}

#[tokio::test]
async fn classifies_errors_without_leaking_the_key() {
    let cases = [
        (
            answering(StatusCode::TOO_MANY_REQUESTS, &[("retry-after", "30")], "").await,
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(30)),
            },
        ),
        (
            answering(StatusCode::INTERNAL_SERVER_ERROR, &[], "oops").await,
            ProviderError::Unavailable {
                reason: "Steam answered with HTTP 500".into(),
            },
        ),
        (
            answering(StatusCode::FORBIDDEN, &[], "<html>Forbidden</html>").await,
            ProviderError::NotConfigured(
                "Steam rejected the request; check STEAM_WEB_API_KEY".into(),
            ),
        ),
    ];
    for (provider, expected) in cases {
        let error = provider
            .fetch_library(&account(STEAM_ID))
            .await
            .unwrap_err();
        assert_eq!(error, expected);
        assert!(!error.to_string().contains(KEY));
    }

    let garbage = answering(StatusCode::OK, &[], "not json").await;
    let error = garbage.fetch_library(&account(STEAM_ID)).await.unwrap_err();
    assert!(
        matches!(error, ProviderError::InvalidResponse { .. }),
        "{error:?}"
    );
    assert!(!error.to_string().contains(KEY));
}

#[tokio::test]
async fn an_unreachable_steam_is_transient() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    drop(listener);
    let provider = SteamProvider::new(
        reqwest::Client::new(),
        SteamConfig {
            api_key: Some(SecretString::from(KEY.to_owned())),
            web_api_url: base.clone(),
            openid_endpoint: base.join("openid/login").unwrap(),
        },
    );
    let error = provider
        .fetch_library(&account(STEAM_ID))
        .await
        .unwrap_err();
    assert!(error.is_transient(), "{error:?}");
    assert!(
        !error.to_string().contains("127.0.0.1"),
        "no URLs in messages"
    );
    assert_eq!(
        provider.health_check().await.status,
        ProviderHealthStatus::Down
    );
}

#[tokio::test]
async fn data_calls_need_the_instance_key() {
    let steam = FakeSteam::start().await;
    let provider = SteamProvider::new(reqwest::Client::new(), steam.config(None));
    let error = provider
        .fetch_library(&account(STEAM_ID))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        ProviderError::NotConfigured("STEAM_WEB_API_KEY is not set".into())
    );
    assert!(
        steam.log.paths().is_empty(),
        "nothing is sent without a key"
    );
}

// --- Linking -----------------------------------------------------------------------------

fn link_request() -> LinkRequest {
    LinkRequest {
        callback_url: Url::parse("http://localhost:3000/accounts/link/steam/callback").unwrap(),
        state: "state-123".into(),
    }
}

/// A positive assertion as Steam sends it back, for `steam_id`.
fn assertion(steam: &FakeSteam, steam_id: &str) -> Vec<(String, String)> {
    let claimed = format!("https://steamcommunity.com/openid/id/{steam_id}");
    [
        ("state", "state-123"),
        ("openid.ns", "http://specs.openid.net/auth/2.0"),
        ("openid.mode", "id_res"),
        (
            "openid.op_endpoint",
            steam.base.join("openid/login").unwrap().as_str(),
        ),
        ("openid.claimed_id", claimed.as_str()),
        ("openid.identity", claimed.as_str()),
        (
            "openid.return_to",
            "http://localhost:3000/accounts/link/steam/callback?state=state-123",
        ),
        ("openid.response_nonce", "2026-12-12T10:00:00Zabc"),
        ("openid.assoc_handle", "1234567890"),
        (
            "openid.signed",
            "signed,op_endpoint,claimed_id,identity,return_to,response_nonce,assoc_handle",
        ),
        ("openid.sig", VALID_SIGNATURE),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

fn replace(mut query: Vec<(String, String)>, key: &str, value: &str) -> Vec<(String, String)> {
    for entry in &mut query {
        if entry.0 == key {
            entry.1 = value.to_owned();
        }
    }
    query
}

async fn complete(
    steam: &FakeSteam,
    query: Vec<(String, String)>,
) -> Result<ah_provider_sdk::model::LinkedAccount, ProviderError> {
    steam
        .provider()
        .complete_link(LinkResponse::Callback {
            request: link_request(),
            query,
        })
        .await
}

#[tokio::test]
async fn begins_linking_with_a_redirect_to_steam() {
    let steam = FakeSteam::start().await;
    let LinkChallenge::Redirect { url } =
        steam.provider().begin_link(link_request()).await.unwrap()
    else {
        panic!("Steam links with a redirect");
    };
    assert!(
        url.as_str()
            .starts_with(steam.base.join("openid/login").unwrap().as_str())
    );
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(
        params["openid.return_to"],
        "http://localhost:3000/accounts/link/steam/callback?state=state-123"
    );
    assert_eq!(params["openid.realm"], "http://localhost:3000/");
}

#[tokio::test]
async fn links_a_verified_steam_account() {
    let steam = FakeSteam::start().await;
    let linked = complete(&steam, assertion(&steam, STEAM_ID)).await.unwrap();
    assert_eq!(linked.external_id.as_str(), STEAM_ID);
    assert_eq!(linked.ownership, AccountOwnership::Verified);
    assert_eq!(
        linked.display_name,
        Field::Available("Pixel Pilgrim".into())
    );
    assert!(
        linked.credential.is_none(),
        "nothing secret is stored for Steam"
    );

    let check = steam
        .log
        .paths()
        .into_iter()
        .find(|entry| entry.starts_with("POST openid"))
        .expect("the assertion was checked with Steam");
    assert!(check.contains("openid.mode=check_authentication"));
}

#[tokio::test]
async fn rejects_forged_or_foreign_assertions() {
    let steam = FakeSteam::start().await;
    let forged_id = "https://steamcommunity.com/openid/id/76561198000000666";
    let cases = [
        (
            "bad signature",
            replace(assertion(&steam, STEAM_ID), "openid.sig", "forged"),
        ),
        (
            "other state",
            replace(assertion(&steam, STEAM_ID), "state", "state-999"),
        ),
        (
            "other return URL",
            replace(
                assertion(&steam, STEAM_ID),
                "openid.return_to",
                "http://evil.example/callback?state=state-123",
            ),
        ),
        (
            "claimed ID swapped",
            replace(assertion(&steam, STEAM_ID), "openid.claimed_id", forged_id),
        ),
        (
            "not a Steam ID",
            replace(
                replace(
                    assertion(&steam, STEAM_ID),
                    "openid.claimed_id",
                    "https://evil.example/id/1",
                ),
                "openid.identity",
                "https://evil.example/id/1",
            ),
        ),
        (
            "claimed ID not signed",
            replace(
                assertion(&steam, STEAM_ID),
                "openid.signed",
                "signed,op_endpoint,identity,return_to,response_nonce,assoc_handle",
            ),
        ),
        (
            "other provider",
            replace(
                assertion(&steam, STEAM_ID),
                "openid.op_endpoint",
                "https://evil.example/openid",
            ),
        ),
        (
            "cancelled",
            replace(assertion(&steam, STEAM_ID), "openid.mode", "cancel"),
        ),
    ];
    for (case, query) in cases {
        assert_eq!(
            complete(&steam, query).await.unwrap_err(),
            ProviderError::Unauthorized,
            "{case}"
        );
    }

    let mut duplicated = assertion(&steam, STEAM_ID);
    duplicated.push(("openid.claimed_id".into(), forged_id.into()));
    assert!(matches!(
        complete(&steam, duplicated).await.unwrap_err(),
        ProviderError::InvalidResponse { .. }
    ));
}

#[tokio::test]
async fn steam_links_only_through_its_sign_in_page() {
    let steam = FakeSteam::start().await;
    let error = steam
        .provider()
        .complete_link(LinkResponse::Input {
            values: Default::default(),
        })
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::InvalidResponse { .. }));
}

// --- Optional check against the real Steam -------------------------------------------------

/// Runs only when a developer sets `STEAM_WEB_API_KEY` and `STEAM_TEST_STEAM_ID` (a public
/// profile): `cargo test -p ah-provider-steam -- --ignored live_smoke_test`. Never in CI.
#[tokio::test]
#[ignore = "calls the real Steam Web API with your own key"]
async fn live_smoke_test() {
    let (Ok(key), Ok(steam_id)) = (
        std::env::var("STEAM_WEB_API_KEY"),
        std::env::var("STEAM_TEST_STEAM_ID"),
    ) else {
        eprintln!("skipped: set STEAM_WEB_API_KEY and STEAM_TEST_STEAM_ID to run it");
        return;
    };
    let provider = SteamProvider::new(
        reqwest::Client::new(),
        SteamConfig::new(Some(SecretString::from(key))),
    );
    let account = account(&steam_id);
    let profile = provider.fetch_profile(&account).await.unwrap();
    println!("profile: {}", profile.display_name);
    let library = provider.fetch_library(&account).await.unwrap();
    let never_played = library
        .iter()
        .filter(|game| game.last_played_at == Field::Unavailable)
        .count();
    println!("games: {} ({never_played} never played)", library.len());

    // The five most played games, plus three never played: different shapes of real data.
    let mut sample: Vec<_> = library.iter().collect();
    sample.sort_by_key(|game| std::cmp::Reverse(game.playtime_minutes.value().copied()));
    let mut games: Vec<_> = sample.iter().take(5).copied().collect();
    games.extend(sample.iter().rev().take(3).copied());

    for game in games {
        let snapshot = provider
            .fetch_game_achievements(&account, &game.game)
            .await
            .unwrap();
        let violations = check_achievements_snapshot(&descriptor(), &snapshot, Utc::now());
        assert!(violations.is_empty(), "{}: {violations:?}", game.title);
        let count = |predicate: &dyn Fn(&ah_provider_sdk::model::ProviderAchievement) -> bool| {
            snapshot
                .achievements
                .iter()
                .filter(|a| predicate(a))
                .count()
        };
        println!(
            "{} ({} min): {} achievements, {} unlocked ({} at an unknown time), {} hidden \
             ({} without description), rarity for {}",
            game.title,
            game.playtime_minutes.value().copied().unwrap_or_default(),
            snapshot.achievements.len(),
            snapshot.unlocks.len(),
            snapshot
                .unlocks
                .iter()
                .filter(|unlock| unlock.unlocked_at == Field::Unavailable)
                .count(),
            count(&|a| a.is_secret == Field::Available(true)),
            count(&|a| a.is_secret == Field::Available(true) && a.description == Field::Unavailable),
            count(&|a| a.global_unlock_rate.is_available()),
        );
    }
}

// --- Request budget ------------------------------------------------------------------------

/// Counts the requests the adapter asked permission for.
#[derive(Default)]
struct CountingBudget(std::sync::atomic::AtomicU32);

#[async_trait::async_trait]
impl ah_provider_sdk::RequestBudget for CountingBudget {
    async fn acquire(&self) -> Result<(), ProviderError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

struct Exhausted;

#[async_trait::async_trait]
impl ah_provider_sdk::RequestBudget for Exhausted {
    async fn acquire(&self) -> Result<(), ProviderError> {
        Err(ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(3600)),
        })
    }
}

#[tokio::test]
async fn asks_the_budget_before_every_request() {
    let steam = FakeSteam::start().await;
    let provider = steam.provider();
    let budget = Arc::new(CountingBudget::default());
    let counted = account(STEAM_ID).with_budget(budget.clone());
    let calls = || budget.0.load(std::sync::atomic::Ordering::SeqCst);

    provider
        .fetch_game_achievements(&counted, &game("100010"))
        .await
        .unwrap();
    assert_eq!(calls(), 3);
    provider
        .fetch_game_achievements(&counted, &game("100020"))
        .await
        .unwrap();
    assert_eq!(calls(), 4, "no stats: one call");
    assert_eq!(
        steam.log.paths().len(),
        4,
        "every request was counted, and only those"
    );

    let error = provider
        .fetch_library(&account(STEAM_ID).with_budget(Arc::new(Exhausted)))
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::RateLimited { .. }));
    assert_eq!(
        steam.log.paths().len(),
        4,
        "nothing is sent past the budget"
    );
}
