//! The RetroAchievements adapter against a local fake of the Web API. No test calls the real
//! RetroAchievements, except `live_smoke_test`, which runs only with a developer's own key.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ah_domain::{
    AccountOwnership, AchievementCategory, AwardKind, CompletionAward, Field, ProviderId,
    UnlockVariant,
};
use ah_provider_retroachievements::{
    API_KEY_FIELD, RetroAchievementsConfig, RetroAchievementsProvider, USERNAME_FIELD, descriptor,
};
use ah_provider_sdk::contract::{check_achievements_snapshot, check_game_summary};
use ah_provider_sdk::model::{
    AccountContext, ExternalAccountId, ExternalGameId, LinkChallenge, LinkRequest, LinkResponse,
    ProviderGameRef, ProviderHealthStatus,
};
use ah_provider_sdk::{GamingProvider, ProviderError};
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use secrecy::{ExposeSecret, SecretString};
use url::Url;

const KEY: &str = "instance-key-0123456789";
const OWN_KEY: &str = "OwnKey9876543210abcdef";
const USERNAME: &str = "PixelPilgrim";
const ULID: &str = "01JABCDEFGHJKMNPQRSTVWXYZ0";
const UNKNOWN_ULID: &str = "01JZZZZZZZZZZZZZZZZZZZZZZZ";
const RATE_LIMITED_ULID: &str = "01JRRRRRRRRRRRRRRRRRRRRRRR";
const BROKEN_ULID: &str = "01JBBBBBBBBBBBBBBBBBBBBBBB";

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

async fn record(State(log): State<Log>, uri: Uri, Query(params): Params) -> Response {
    log.0.lock().unwrap().push(uri.to_string());
    let param = |name: &str| params.get(name).map(String::as_str).unwrap_or_default();
    if param("y") != KEY && param("y") != OWN_KEY {
        return json(
            StatusCode::UNAUTHORIZED,
            r#"{"message":"Unauthenticated."}"#,
        );
    }
    let user = param("u");
    if user == RATE_LIMITED_ULID {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "30")],
            "Too Many Attempts.",
        )
            .into_response();
    }
    if user == BROKEN_ULID {
        return json(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"message":"Server Error"}"#,
        );
    }
    let known = user == USERNAME || user == ULID;

    match uri.path() {
        "/API/API_GetUserProfile.php" if known => {
            json(StatusCode::OK, include_str!("fixtures/user_profile.json"))
        }
        "/API/API_GetUserProfile.php" => json(StatusCode::NOT_FOUND, "[]"),
        // Two games per page, whatever the requested count, to exercise paging.
        "/API/API_GetUserCompletionProgress.php" if known && param("o") == "0" => json(
            StatusCode::OK,
            include_str!("fixtures/completion_progress_page1.json"),
        ),
        "/API/API_GetUserCompletionProgress.php" if known && param("o") == "2" => json(
            StatusCode::OK,
            include_str!("fixtures/completion_progress_page2.json"),
        ),
        "/API/API_GetUserCompletionProgress.php" => {
            json(StatusCode::OK, r#"{"Count":0,"Total":0,"Results":[]}"#)
        }
        "/API/API_GetUserRecentlyPlayedGames.php" if known => json(
            StatusCode::OK,
            include_str!("fixtures/recently_played.json"),
        ),
        "/API/API_GetUserRecentlyPlayedGames.php" => json(StatusCode::OK, "[]"),
        "/API/API_GetGameInfoAndUserProgress.php" if known && param("g") == "1001" => json(
            StatusCode::OK,
            include_str!("fixtures/game_progress_1001.json"),
        ),
        "/API/API_GetGameInfoAndUserProgress.php" => json(StatusCode::OK, "[]"),
        "/API/API_GetAchievementsEarnedBetween.php" if known => {
            json(StatusCode::OK, include_str!("fixtures/earned_between.json"))
        }
        "/API/API_GetAchievementsEarnedBetween.php" => json(StatusCode::OK, "[]"),
        "/API/API_GetConsoleIDs.php" => json(
            StatusCode::OK,
            r#"[{"ID":1,"Name":"Genesis/Mega Drive","Active":true,"IsGameSystem":true}]"#,
        ),
        _ => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

async fn serve(router: Router) -> Url {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Url::parse(&format!("http://{address}/")).unwrap()
}

struct FakeRetro {
    base: Url,
    log: Log,
}

impl FakeRetro {
    async fn start() -> Self {
        let log = Log::default();
        let router = Router::new().fallback(record).with_state(log.clone());
        Self {
            base: serve(router).await,
            log,
        }
    }

    fn provider_with(&self, key: Option<&str>) -> RetroAchievementsProvider {
        RetroAchievementsProvider::new(
            reqwest::Client::new(),
            RetroAchievementsConfig {
                api_key: key.map(|key| SecretString::from(key.to_owned())),
                api_url: self.base.join("API/").unwrap(),
                // Images and profile links keep the real hosts: they are only built, never
                // fetched.
                ..RetroAchievementsConfig::new(None)
            },
        )
    }

    fn provider(&self) -> RetroAchievementsProvider {
        self.provider_with(Some(KEY))
    }
}

fn account(ulid: &str) -> AccountContext {
    AccountContext::new(
        ProviderId::new("retroachievements").unwrap(),
        ExternalAccountId::new(ulid).unwrap(),
    )
}

fn game(id: &str) -> ProviderGameRef {
    ProviderGameRef {
        external_id: ExternalGameId::new(id).unwrap(),
    }
}

fn link_request() -> LinkRequest {
    LinkRequest {
        callback_url: Url::parse("http://localhost:3000/accounts/link/retroachievements/callback")
            .unwrap(),
        state: "state".into(),
    }
}

fn username(value: &str) -> LinkResponse {
    LinkResponse::Input {
        values: BTreeMap::from([(
            USERNAME_FIELD.to_owned(),
            SecretString::from(value.to_owned()),
        )]),
    }
}

fn username_and_key(user: &str, key: &str) -> LinkResponse {
    LinkResponse::Input {
        values: BTreeMap::from([
            (
                USERNAME_FIELD.to_owned(),
                SecretString::from(user.to_owned()),
            ),
            (API_KEY_FIELD.to_owned(), SecretString::from(key.to_owned())),
        ]),
    }
}

// --- Linking ---------------------------------------------------------------------------------

#[tokio::test]
async fn links_a_public_profile_by_username() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider();

    let challenge = provider.begin_link(link_request()).await.unwrap();
    let LinkChallenge::Input { fields } = challenge else {
        panic!("RetroAchievements asks for a username, not a redirect");
    };
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].name, USERNAME_FIELD);
    assert!(!fields[0].secret && fields[0].required);
    assert_eq!(fields[1].name, API_KEY_FIELD);
    assert!(
        fields[1].secret && !fields[1].required,
        "the user's own key is optional and write-only"
    );

    let linked = provider
        .complete_link(username(&format!("  {USERNAME} ")))
        .await
        .unwrap();
    assert_eq!(
        linked.external_id.as_str(),
        ULID,
        "the stable ULID, not the name"
    );
    assert_eq!(linked.display_name, Field::Available(USERNAME.into()));
    assert_eq!(
        linked.ownership,
        AccountOwnership::PublicProfile,
        "a public profile, not a proven account"
    );
    assert!(linked.credential.is_none());
    assert_eq!(
        linked.profile_url.value().map(Url::as_str),
        Some("https://retroachievements.org/user/PixelPilgrim")
    );

    assert_eq!(
        provider
            .complete_link(username("NoSuchPlayer"))
            .await
            .unwrap_err(),
        ProviderError::NotFound
    );
    let before = retro.log.paths().len();
    assert_eq!(
        provider.complete_link(username("a/b?c")).await.unwrap_err(),
        ProviderError::NotFound
    );
    assert_eq!(
        retro.log.paths().len(),
        before,
        "not sent to RetroAchievements"
    );

    let callback = provider
        .complete_link(LinkResponse::Callback {
            request: link_request(),
            query: Vec::new(),
        })
        .await;
    assert!(matches!(
        callback,
        Err(ProviderError::InvalidResponse { .. })
    ));
}

#[tokio::test]
async fn links_with_the_users_own_key() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider_with(None);

    let linked = provider
        .complete_link(username_and_key(USERNAME, &format!(" {OWN_KEY} ")))
        .await
        .unwrap();
    assert_eq!(linked.external_id.as_str(), ULID);
    assert_eq!(
        linked.credential.as_ref().map(ExposeSecret::expose_secret),
        Some(OWN_KEY),
        "kept to be stored encrypted"
    );
    assert!(retro.log.paths()[0].contains(&format!("y={OWN_KEY}")));

    assert_eq!(
        provider
            .complete_link(username_and_key(USERNAME, "WrongKey123"))
            .await
            .unwrap_err(),
        ProviderError::Unauthorized,
        "a rejected own key is the user's to fix"
    );
    let before = retro.log.paths().len();
    assert_eq!(
        provider
            .complete_link(username_and_key(USERNAME, "not a key&y=x"))
            .await
            .unwrap_err(),
        ProviderError::Unauthorized
    );
    assert_eq!(retro.log.paths().len(), before, "not sent");

    let blank = retro
        .provider()
        .complete_link(username_and_key(USERNAME, "  "))
        .await
        .unwrap();
    assert!(blank.credential.is_none(), "a blank key means none");
    assert!(
        retro
            .log
            .paths()
            .last()
            .unwrap()
            .contains(&format!("y={KEY}"))
    );
}

#[tokio::test]
async fn linking_needs_the_instance_key() {
    let retro = FakeRetro::start().await;
    let error = retro
        .provider_with(None)
        .complete_link(username(USERNAME))
        .await
        .unwrap_err();
    assert!(
        matches!(error, ProviderError::NotConfigured(ref reason) if reason.contains("RA_WEB_API_KEY"))
    );
    assert!(retro.log.paths().is_empty());
}

// --- Data ------------------------------------------------------------------------------------

#[tokio::test]
async fn reads_the_profile_with_its_point_totals() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider();
    let profile = provider.fetch_profile(&account(ULID)).await.unwrap();
    assert_eq!(profile.external_id.as_str(), ULID);
    assert_eq!(profile.display_name, USERNAME);
    assert_eq!(
        profile.avatar_url.value().map(Url::as_str),
        Some("https://media.retroachievements.org/UserPic/PixelPilgrim.png")
    );
    let totals: Vec<_> = profile
        .score_totals
        .iter()
        .map(|score| (score.kind().to_string(), score.value()))
        .collect();
    assert_eq!(
        totals,
        [
            ("retroachievements:points".to_owned(), 1520),
            ("retroachievements:softcore-points".to_owned(), 35),
            ("retroachievements:retropoints".to_owned(), 4210),
        ]
    );
    assert!(
        retro.log.paths()[0].contains(&format!("u={ULID}")),
        "by ULID"
    );

    assert_eq!(
        provider
            .fetch_profile(&account(UNKNOWN_ULID))
            .await
            .unwrap_err(),
        ProviderError::NotFound
    );
}

#[tokio::test]
async fn reads_the_whole_library_across_pages() {
    let retro = FakeRetro::start().await;
    let library = retro
        .provider()
        .fetch_library(&account(ULID))
        .await
        .unwrap();
    let ids: Vec<_> = library
        .iter()
        .map(|game| game.game.external_id.as_str())
        .collect();
    assert_eq!(ids, ["1001", "1002", "1003"]);

    let lantern = &library[0];
    assert_eq!(lantern.title, "Lantern Quest");
    assert_eq!(
        lantern.platform,
        Field::Available("SNES/Super Famicom".into())
    );
    assert_eq!(
        lantern.icon_url.value().map(Url::as_str),
        Some("https://media.retroachievements.org/Images/000101.png")
    );
    assert_eq!(lantern.achievements_total, Field::Available(4));
    assert_eq!(lantern.achievements_unlocked, Field::Available(2));
    assert_eq!(
        lantern.last_played_at.value().map(ToString::to_string),
        Some("2026-11-30 20:15:00 UTC".to_owned())
    );
    assert_eq!(
        lantern.playtime_minutes,
        Field::Unsupported,
        "reported per game, with the achievements"
    );
    assert_eq!(lantern.completion_award, Field::Unavailable, "no award yet");

    assert_eq!(
        library[1].last_played_at,
        Field::Unavailable,
        "not among the recently played games: unknown, not invented"
    );
    assert_eq!(
        library[1].completion_award,
        Field::Available(CompletionAward {
            kind: AwardKind::Mastered,
            awarded_at: Some("2025-06-01T18:00:00Z".parse().unwrap()),
        })
    );
    for game in &library {
        let violations = check_game_summary(&descriptor(), game);
        assert!(violations.is_empty(), "{violations:?}");
    }
    let tiny = &library[2];
    assert_eq!(
        tiny.icon_url,
        Field::Unavailable,
        "unexpected image paths are dropped"
    );
    assert_eq!(
        tiny.achievements_total,
        Field::Available(20),
        "numbers sent as strings"
    );
    assert_eq!(
        tiny.completion_award,
        Field::Available(CompletionAward {
            kind: AwardKind::BeatenSoftcore,
            awarded_at: None,
        }),
        "an award without a date keeps its kind"
    );

    let requests = retro.log.paths();
    let pages: Vec<_> = requests
        .iter()
        .filter(|path| path.contains("GetUserCompletionProgress"))
        .collect();
    assert_eq!(pages.len(), 2);
    assert!(pages[0].contains("o=0") && pages[0].contains("c=500"));
    assert!(pages[1].contains("o=2"));
    assert!(
        requests
            .iter()
            .any(|path| path.contains("GetUserRecentlyPlayedGames") && path.contains("c=50"))
    );
}

#[tokio::test]
async fn reads_achievements_with_softcore_and_hardcore_unlocks() {
    let retro = FakeRetro::start().await;
    let snapshot = retro
        .provider()
        .fetch_game_achievements(&account(ULID), &game("1001"))
        .await
        .unwrap();

    let violations = check_achievements_snapshot(&descriptor(), &snapshot, Utc::now());
    assert!(violations.is_empty(), "{violations:?}");
    assert_eq!(
        snapshot.playtime_minutes,
        Field::Available(91),
        "5,430 seconds, to the nearest minute"
    );

    let ids: Vec<_> = snapshot
        .achievements
        .iter()
        .map(|achievement| achievement.id.as_str())
        .collect();
    assert_eq!(ids, ["5002", "5001", "5003", "5004"], "in display order");

    let first_light = &snapshot.achievements[1];
    assert_eq!(first_light.name, Field::Available("First Light".into()));
    assert_eq!(first_light.is_secret, Field::Unsupported);
    assert_eq!(first_light.trophy_grade, Field::Unsupported);
    assert_eq!(
        first_light
            .score
            .value()
            .map(|score| (score.kind().to_string(), score.value())),
        Some(("retroachievements:points".to_owned(), 10))
    );
    assert_eq!(
        first_light.category,
        Field::Available(AchievementCategory::Progression)
    );
    assert_eq!(
        first_light
            .global_unlock_rate
            .value()
            .map(|rate| rate.value()),
        Some(75.0),
        "300 of 400 players"
    );
    assert_eq!(
        first_light.icon_url.value().map(Url::as_str),
        Some("https://media.retroachievements.org/Badge/123456.png")
    );
    assert_eq!(
        first_light.locked_icon_url.value().map(Url::as_str),
        Some("https://media.retroachievements.org/Badge/123456_lock.png")
    );
    assert_eq!(first_light.metadata["retroachievements"]["retropoints"], 14);

    assert_eq!(
        snapshot.achievements[0].category,
        Field::Unavailable,
        "no type"
    );
    assert_eq!(
        snapshot.achievements[2].category,
        Field::Available(AchievementCategory::WinCondition)
    );
    let untouched = &snapshot.achievements[3];
    assert_eq!(
        untouched.description,
        Field::Unavailable,
        "empty, not invented"
    );
    assert_eq!(
        untouched.icon_url,
        Field::Unavailable,
        "unsafe badge names are dropped"
    );

    let unlocks: Vec<_> = snapshot
        .unlocks
        .iter()
        .map(|unlock| {
            (
                unlock.achievement.as_str(),
                unlock.variant,
                unlock.unlocked_at.value().map(ToString::to_string),
            )
        })
        .collect();
    assert_eq!(
        unlocks,
        [
            (
                "5002",
                UnlockVariant::Standard,
                Some("2026-11-30 20:10:00 UTC".to_owned())
            ),
            (
                "5001",
                UnlockVariant::Standard,
                Some("2026-11-29 19:00:00 UTC".to_owned())
            ),
            (
                "5001",
                UnlockVariant::Hardcore,
                Some("2026-11-29 19:00:00 UTC".to_owned())
            ),
        ],
        "a hardcore unlock is also an unlock; locked achievements have none"
    );
}

#[tokio::test]
async fn unknown_games_are_not_found() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider();
    assert_eq!(
        provider
            .fetch_game_achievements(&account(ULID), &game("9999"))
            .await
            .unwrap_err(),
        ProviderError::NotFound
    );
    let before = retro.log.paths().len();
    assert_eq!(
        provider
            .fetch_game_achievements(&account(ULID), &game("not-a-number"))
            .await
            .unwrap_err(),
        ProviderError::NotFound
    );
    assert_eq!(
        retro.log.paths().len(),
        before,
        "not sent to RetroAchievements"
    );
}

#[tokio::test]
async fn reads_the_unlocks_since_a_date() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider();
    let since = Utc::now() - chrono::Duration::days(30);
    let events = provider
        .fetch_unlocks_since(&account(ULID), since)
        .await
        .unwrap();
    let unlocks: Vec<_> = events
        .iter()
        .map(|event| {
            (
                event.game.external_id.as_str(),
                event.unlock.achievement.as_str(),
                event.unlock.variant,
            )
        })
        .collect();
    assert_eq!(
        unlocks,
        [
            ("1001", "5001", UnlockVariant::Standard),
            ("1001", "5001", UnlockVariant::Hardcore),
            ("1001", "5002", UnlockVariant::Standard),
        ]
    );
    let request = retro.log.paths().pop().unwrap();
    assert!(request.contains(&format!("f={}", since.timestamp())));

    let before = retro.log.paths().len();
    let future = provider
        .fetch_unlocks_since(&account(ULID), Utc::now() + chrono::Duration::hours(1))
        .await
        .unwrap();
    assert!(future.is_empty());
    assert_eq!(retro.log.paths().len(), before);
}

#[tokio::test]
async fn uses_the_account_key_when_it_has_one() {
    let retro = FakeRetro::start().await;
    let provider = retro.provider_with(None);
    let own = account(ULID).with_credential(Some(SecretString::from(OWN_KEY.to_owned())));
    provider.fetch_profile(&own).await.unwrap();
    assert!(retro.log.paths()[0].contains(&format!("y={OWN_KEY}")));

    assert!(matches!(
        provider.fetch_profile(&account(ULID)).await.unwrap_err(),
        ProviderError::NotConfigured(_)
    ));
}

// --- Errors ----------------------------------------------------------------------------------

#[tokio::test]
async fn classifies_errors_without_leaking_the_key() {
    let retro = FakeRetro::start().await;

    let wrong_instance_key = retro
        .provider_with(Some("wrong-instance-key"))
        .fetch_profile(&account(ULID))
        .await
        .unwrap_err();
    assert!(
        matches!(wrong_instance_key, ProviderError::NotConfigured(ref reason) if reason.contains("RA_WEB_API_KEY"))
    );
    assert!(
        !wrong_instance_key
            .to_string()
            .contains("wrong-instance-key")
    );

    let wrong_own_key = retro
        .provider()
        .fetch_profile(
            &account(ULID).with_credential(Some(SecretString::from("wrong-own-key".to_owned()))),
        )
        .await
        .unwrap_err();
    assert_eq!(
        wrong_own_key,
        ProviderError::Unauthorized,
        "the user re-enters their key"
    );
    assert!(wrong_own_key.requires_user_action());

    let limited = retro
        .provider()
        .fetch_library(&account(RATE_LIMITED_ULID))
        .await
        .unwrap_err();
    assert_eq!(
        limited,
        ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(30))
        }
    );

    let broken = retro
        .provider()
        .fetch_profile(&account(BROKEN_ULID))
        .await
        .unwrap_err();
    assert!(matches!(broken, ProviderError::Unavailable { .. }));
    assert!(broken.is_transient());
    assert!(!broken.to_string().contains(KEY));
}

#[tokio::test]
async fn health_needs_the_instance_key() {
    let retro = FakeRetro::start().await;
    assert_eq!(
        retro.provider().health_check().await.status,
        ProviderHealthStatus::Operational
    );
    let unconfigured = retro.provider_with(None).health_check().await;
    assert_eq!(unconfigured.status, ProviderHealthStatus::Degraded);
    assert!(unconfigured.detail.unwrap().contains("RA_WEB_API_KEY"));
}

// --- Live ------------------------------------------------------------------------------------

/// One request per `interval`, like the sync engine's limiter: RetroAchievements answers `429`
/// to requests sent back to back.
struct Paced {
    interval: Duration,
    last: tokio::sync::Mutex<Option<tokio::time::Instant>>,
}

impl Paced {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: tokio::sync::Mutex::new(None),
        }
    }

    async fn wait(&self) {
        let mut last = self.last.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + self.interval).await;
        }
        *last = Some(tokio::time::Instant::now());
    }
}

#[async_trait::async_trait]
impl ah_provider_sdk::RequestBudget for Paced {
    async fn acquire(&self) -> Result<(), ProviderError> {
        self.wait().await;
        Ok(())
    }
}

/// Calls the real RetroAchievements with a developer's own key:
/// `RA_WEB_API_KEY=… RA_TEST_USER=<username> cargo test -p ah-provider-retroachievements
/// --test adapter -- --ignored live_smoke_test --nocapture`. Skipped without both variables, so
/// `--include-ignored` runs stay offline. Never in CI.
#[tokio::test]
#[ignore = "calls the real RetroAchievements; needs RA_WEB_API_KEY and RA_TEST_USER"]
async fn live_smoke_test() {
    let (Ok(key), Ok(user)) = (
        std::env::var("RA_WEB_API_KEY"),
        std::env::var("RA_TEST_USER"),
    ) else {
        eprintln!("skipped: set RA_WEB_API_KEY and RA_TEST_USER to run it");
        return;
    };
    let provider = RetroAchievementsProvider::new(
        reqwest::Client::builder()
            .user_agent("AchievementHub-live-test")
            .build()
            .unwrap(),
        RetroAchievementsConfig::new(Some(SecretString::from(key.clone()))),
    );
    let pace = Arc::new(Paced::new(Duration::from_millis(1500)));
    pace.wait().await;
    assert_eq!(
        provider.health_check().await.status,
        ProviderHealthStatus::Operational
    );

    pace.wait().await;
    let linked = provider.complete_link(username(&user)).await.unwrap();
    println!(
        "linked: ULID of {} chars",
        linked.external_id.as_str().len()
    );
    // The same key given as the user's own: checked against the live API, then kept.
    pace.wait().await;
    let with_own_key = provider
        .complete_link(username_and_key(&user, &key))
        .await
        .unwrap();
    assert_eq!(with_own_key.external_id, linked.external_id);
    assert!(with_own_key.credential.is_some());
    pace.wait().await;
    assert_eq!(
        provider
            .complete_link(username_and_key(&user, "WrongKey0000000000000000000000"))
            .await
            .unwrap_err(),
        ProviderError::Unauthorized,
        "RetroAchievements rejects an unknown key"
    );
    println!("own key: accepted, and a wrong one rejected");
    let context = account(linked.external_id.as_str()).with_budget(pace.clone());
    let profile = provider.fetch_profile(&context).await.unwrap();
    println!("profile: {} score totals", profile.score_totals.len());

    let library = provider.fetch_library(&context).await.unwrap();
    let with_last_played = library
        .iter()
        .filter(|game| game.last_played_at.value().is_some())
        .count();
    let with_icon = library
        .iter()
        .filter(|game| game.icon_url.value().is_some())
        .count();
    println!(
        "library: {} games, {with_icon} with an icon, {with_last_played} with a last play time",
        library.len()
    );
    assert_eq!(
        with_icon,
        library.len(),
        "every game icon passes the URL check"
    );
    for game in &library {
        let violations = check_game_summary(&descriptor(), game);
        assert!(violations.is_empty(), "{violations:?}");
    }
    let with_award = library
        .iter()
        .filter(|game| game.completion_award.value().is_some())
        .count();
    println!("awards: {with_award} games with an award");

    if let Some(game) = library
        .iter()
        .find(|game| matches!(game.achievements_unlocked, Field::Available(n) if n > 0))
    {
        let snapshot = provider
            .fetch_game_achievements(&context, &game.game)
            .await
            .unwrap();
        let violations = check_achievements_snapshot(&descriptor(), &snapshot, Utc::now());
        assert!(violations.is_empty(), "{violations:?}");
        let hardcore = snapshot
            .unlocks
            .iter()
            .filter(|unlock| unlock.variant == UnlockVariant::Hardcore)
            .count();
        let with_badges = snapshot
            .achievements
            .iter()
            .filter(|a| a.icon_url.value().is_some() && a.locked_icon_url.value().is_some())
            .count();
        let with_rarity = snapshot
            .achievements
            .iter()
            .filter(|a| a.global_unlock_rate.value().is_some())
            .count();
        let with_category = snapshot
            .achievements
            .iter()
            .filter(|a| a.category.value().is_some())
            .count();
        println!(
            "game: playtime {}, {with_category} achievements with a category",
            if snapshot.playtime_minutes.value().is_some() {
                "reported"
            } else {
                "missing"
            }
        );
        assert!(snapshot.playtime_minutes.value().is_some());
        println!(
            "game: {} achievements ({with_badges} with badges, {with_rarity} with a rarity), \
             {} unlocks ({hardcore} hardcore)",
            snapshot.achievements.len(),
            snapshot.unlocks.len()
        );
        assert_eq!(with_badges, snapshot.achievements.len());
        assert_eq!(
            game.achievements_unlocked,
            Field::Available(
                u32::try_from(
                    snapshot
                        .unlocks
                        .iter()
                        .filter(|unlock| unlock.variant == UnlockVariant::Standard)
                        .count()
                )
                .unwrap()
            ),
            "the library count matches the game's unlocks"
        );
    }

    let since = Utc::now() - chrono::Duration::days(365);
    let events = provider.fetch_unlocks_since(&context, since).await.unwrap();
    println!("unlocks in the last year: {}", events.len());
}
