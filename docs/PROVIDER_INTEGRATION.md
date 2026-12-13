# Provider Integration

This document defines how gaming providers plug into AchievementHub, records the feasibility
analysis of each integration, and documents known API limitations. It is the reference for anyone
writing or reviewing a provider adapter.

> Research snapshot: **December 2026**. API terms and availability change. Re-verify a provider's
> documentation and terms before starting or changing its adapter, and update this file in the same
> pull request.

## 1. Integration status

| Provider | Status | Planned milestone | Summary |
|----------|--------|-------------------|---------|
| Steam | **Available** | M3 | Official Steam Web API with an instance API key. Steam OpenID 2.0 for account linking. Verified against the live API in Milestone 3. |
| RetroAchievements | **In development** | M4 | Official Web API with a web API key. Hardcore and softcore unlocks are both available. The adapter exists (4a); linking, sync and UI follow. |
| PlayStation Network | **Unavailable** | M7 (re-evaluation) | No public Sony API. Community access relies on undocumented endpoints and session tokens. |
| Xbox Network | **Unavailable** | M7 (feasibility) | Documented REST and OAuth exist, but they are framed for Xbox title websites. Eligibility of a third-party app is unconfirmed. |
| GOG | **Unavailable** | M7 (analysis) | No official public API for user achievements. |
| Epic Games | **Unavailable** | M7 (analysis) | Epic Online Services achievements are scoped to a developer's own product. |
| Ubisoft Connect | **Unavailable** | — | No public API. |
| EA app | **Unavailable** | — | No public API. |
| Nintendo | **Unavailable** | — | No achievement system and no public API. |

Status definitions:

* **Available**: the adapter is implemented, tested against fixtures and verified against the live
  API. Only this status may appear as "supported" in the README or the UI.
* **In development**: an adapter is being built on a branch or behind a feature flag.
* **Planned**: feasibility is confirmed and the work is scheduled. No adapter is shipped yet.
* **Unavailable**: no legitimate, documented integration exists today. The provider has a
  descriptor (so the UI can explain why) but **no adapter**.

As of Milestone 3, **Steam is Available**: its adapter, account linking, synchronization and game pages were verified against the live Steam Web API. Every other provider is Planned or Unavailable.

## 2. Legitimacy policy

A provider adapter is accepted only if **all** of these hold:

1. It uses an **official, documented API**, or a documented third-party API that the provider
   explicitly authorizes.
2. Authentication is a **user-authorized flow** (OpenID, OAuth) or a **provider-issued API key**
   whose terms allow this use.
3. It **never asks for or stores a gaming account password**, and never asks users to copy session
   cookies or tokens out of their browser.
4. It does **not scrape** web pages and does not impersonate another application (for example by
   reusing an official client ID).
5. It respects published rate limits. When none are published, it uses conservative defaults and
   backs off on `429` and `5xx` responses.
6. Its limitations are documented in this file.

If an integration fails this policy, the provider stays **Unavailable** and gets a descriptor and a
documented explanation instead of an adapter.

## 3. Provider contract _(implemented in M2a: `crates/provider-sdk`)_

The contract adapts the original sketch (`authenticate` / `get_profile` / `get_games` /
`get_achievements` / `get_progress`) to what providers actually expose:

* Linking is **two-step** for OpenID and OAuth (redirect, then callback), so `authenticate` becomes
  `begin_link` + `complete_link`. Providers linked with a form instead (a public username, an
  optional own API key) declare its inputs in their descriptor (`link_form`), and the core passes
  the submitted values to `complete_link`.
* Most APIs return achievement definitions and the user's unlock state together, or need both to be
  meaningful. `get_achievements` and `get_progress` are therefore merged into one snapshot call.
* Incremental sync is an optional capability (`fetch_unlocks_since`).

The excerpts below summarize the code. The source in `crates/provider-sdk/src` is authoritative.

```rust
/// Static description of a provider. It exists even when the provider is disabled or unavailable.
pub struct ProviderDescriptor {
    pub id: ProviderId,                   // "steam", "retroachievements", ...
    pub display_name: String,
    pub status: IntegrationStatus,        // Available | InDevelopment | Planned | Unavailable
    pub summary: String,
    pub unavailable_reason: Option<String>, // required when Unavailable
    pub auth_methods: Vec<AuthMethod>,    // OpenId2 | OAuth2 | ProviderApiKey | PublicProfile
    pub capabilities: CapabilitySet,
    pub metrics: Vec<MetricDescriptor>,   // e.g. retroachievements:points
    pub rate_limit: Option<RateLimitPolicy>, // enforced by the sync engine, not by adapters
    pub documentation_url: Option<String>,
    pub terms_url: Option<String>,
    pub roadmap: Option<String>,          // e.g. "Milestone 3"
    pub instance_settings: Vec<InstanceSetting>, // e.g. STEAM_WEB_API_KEY (secret, required)
    pub link_form: Vec<LinkField>,        // inputs of providers linked with a form; else empty
}

/// One input of a link form. Secret inputs (keys) are write-only and stored only encrypted.
pub struct LinkField {
    pub name: String,                     // a-z, 0-9, _; the key in LinkResponse::Input
    pub label: String,
    pub description: Option<String>,
    pub secret: bool,
    pub required: bool,
}

pub enum Capability {
    Profile,
    Library,
    Playtime,
    AchievementSchema,
    AchievementProgress,
    UnlockTimestamps,
    HiddenAchievements,
    GlobalRarity,
    AchievementPoints,
    TrophyGrades,
    HardcoreMode,
    CompletionAwards,
    RecentUnlocks, // enables incremental sync
}

#[async_trait]
pub trait GamingProvider: Send + Sync + 'static {
    fn descriptor(&self) -> &ProviderDescriptor;

    /// Cheap reachability check, used by the provider health monitor.
    async fn health_check(&self) -> ProviderHealth;

    /// Starts linking: a redirect URL (OpenID or OAuth) or a description of the input needed.
    async fn begin_link(&self, request: LinkRequest) -> Result<LinkChallenge, ProviderError>;

    /// Completes linking: verifies the callback or input and identifies the external account.
    async fn complete_link(&self, response: LinkResponse) -> Result<LinkedAccount, ProviderError>;

    async fn fetch_profile(&self, account: &AccountContext)
        -> Result<ProviderProfile, ProviderError>;

    async fn fetch_library(&self, account: &AccountContext)
        -> Result<Vec<ProviderGameSummary>, ProviderError>;

    /// Achievement definitions and this account's unlock state for one game.
    async fn fetch_game_achievements(
        &self,
        account: &AccountContext,
        game: &ProviderGameRef,
    ) -> Result<GameAchievementsSnapshot, ProviderError>;

    /// Optional: unlocks since a point in time. Requires `Capability::RecentUnlocks`.
    async fn fetch_unlocks_since(
        &self,
        _account: &AccountContext,
        _since: DateTime<Utc>,
    ) -> Result<Vec<ProviderUnlockEvent>, ProviderError> {
        Err(ProviderError::Unsupported(Capability::RecentUnlocks))
    }
}
```

### 3.1 Provider DTOs

Adapters return provider DTOs, never domain entities or database rows. Optional values use
`Field<T>` from `ah-domain`, and adapters never return `Field::NotSynced`:

```rust
pub struct ProviderAchievement {
    pub id: ExternalAchievementId,       // non-empty, as the provider spells it
    pub name: Field<String>,
    pub description: Field<String>,      // Unavailable when the provider withholds it
    pub icon_url: Field<Url>,
    pub locked_icon_url: Field<Url>,
    pub is_secret: Field<bool>,          // Unsupported without HiddenAchievements
    pub score: Field<Score>,             // Unsupported on Steam
    pub trophy_grade: Field<TrophyGrade>,
    pub category: Field<AchievementCategory>, // progression / win_condition / missable
    pub global_unlock_rate: Field<Percentage>,
    pub display_order: Field<u32>,
    pub metadata: serde_json::Value,     // adapter-specific, namespaced, never interpreted by the core
}

pub struct ProviderUnlock {
    pub achievement: ExternalAchievementId,
    pub variant: UnlockVariant,          // Standard | Hardcore
    pub unlocked_at: Field<DateTime<Utc>>, // Unavailable when unlocked but the time is unknown
}

pub struct ProviderGameSummary {         // one library entry
    pub game: ProviderGameRef,
    pub title: String,
    pub platform: Field<String>,
    pub icon_url: Field<Url>,
    pub cover_url: Field<Url>,
    pub playtime_minutes: Field<u64>,    // may be Unsupported when the snapshot reports it
    pub last_played_at: Field<DateTime<Utc>>,
    pub achievements_total: Field<u32>,  // when the library reports counts
    pub achievements_unlocked: Field<u32>,
    pub completion_award: Field<CompletionAward>, // highest award; Unavailable: none yet
}

pub struct GameAchievementsSnapshot {    // one game's achievements and the player's unlocks
    pub game: ProviderGameRef,
    pub achievements: Vec<ProviderAchievement>,
    pub unlocks: Vec<ProviderUnlock>,
    pub playtime_minutes: Field<u64>,    // for providers that report playtime per game only
}
```

`contract::check_game_summary` and `contract::check_achievements_snapshot` check these against the
descriptor's capabilities; the core runs both before storing a game.

### 3.2 Errors

```rust
pub enum ProviderError {
    Unsupported(Capability),                       // never retried
    NotConfigured(String),                         // e.g. instance API key missing
    Unauthorized,                                  // credentials revoked or expired: re-link
    PrivateProfile,                                // user must change privacy settings
    NotFound,                                      // account or game does not exist
    RateLimited { retry_after: Option<Duration> }, // transient: back off
    Unavailable { reason: String },                // network, timeout, 5xx: transient
    InvalidResponse { reason: String },            // schema drift: alert, do not retry quickly
}
```

`ProviderError::is_transient()` drives retries. Messages are sanitized before they are persisted:
they never include API keys, tokens or full request URLs with query strings.

### 3.3 Shared infrastructure adapters receive

* A shared `reqwest::Client` with timeouts, a `User-Agent` of
  `AchievementHub/<version> (+<repository url>)`, and TLS via rustls.
* A per-provider **rate limiter** (token bucket and daily cap) and **circuit breaker** managed by
  the sync engine. Adapters do not implement their own throttling: they call
  `account.budget.acquire().await?` before **every** HTTP request, so an operation that needs
  several requests (Steam: definitions, unlocks and rarity) is paced and counted correctly.
* An `AccountContext` with the external account ID, decrypted credentials (`SecretString`) valid
  only for the duration of the call, the preferred locale (`AH_DEFAULT_LOCALE`) and the budget.

### 3.4 Testing requirements for every adapter

* Unit tests that map recorded, scrubbed JSON fixtures to provider DTOs, including edge cases:
  hidden achievements, missing timestamps, games without achievements, private profiles.
* The shared **contract checks** in `ah_provider_sdk::contract`, run on every fixture:
  * `check_descriptor`: an unavailable provider explains why and declares nothing; an integrated
    one has an auth method and achievement definitions; metrics belong to the provider and come
    with the `AchievementPoints` capability; URLs use https.
  * `check_achievements_snapshot`: unlocks refer to known achievements, are not duplicated and
    are not in the future; hardcore unlocks need `HardcoreMode`; scores use declared metrics;
    a field is `Unsupported` exactly when its capability is missing; nothing is `NotSynced`.
* Error classification tests for `401`, `403`, `404`, `429` and `5xx` responses, against a local
  fake of the provider (an Axum server started by the test).
* No test may call the real provider API in CI. An optional `#[ignore]`d smoke test may run
  locally with the developer's own key.

## 4. Steam

**Status: Available (M3).** Verified against the live Steam Web API. The adapter lives in
`crates/provider-steam` (`ah-provider-steam`).

| Item | Details |
|------|---------|
| Documentation | Steamworks Web API overview: <https://partner.steamgames.com/doc/webapi_overview> |
| Terms | Steam Web API Terms of Use: <https://steamcommunity.com/dev/apiterms> |
| Authentication (data) | Instance-level Steam Web API key (`STEAM_WEB_API_KEY`), registered by the instance operator at <https://steamcommunity.com/dev/apikey>. Each self-hosted instance uses its own key. |
| Account linking | Steam OpenID 2.0 (`https://steamcommunity.com/openid/login`). The verified `claimed_id` gives the SteamID64. No secret is stored. The assertion must be verified with `openid.mode=check_authentication`. |
| Rate limit | 100,000 calls per day per key (Terms of Use). No per-second limit is published. Default budget: 1 request/second with a small burst, configurable. |

### Endpoints

| Purpose | Endpoint |
|---------|----------|
| Profile | `ISteamUser/GetPlayerSummaries/v2` |
| Library and playtime | `IPlayerService/GetOwnedGames/v1` (`include_appinfo=1`, `include_played_free_games=1`) |
| Achievement schema | `ISteamUserStats/GetSchemaForGame/v2` |
| Unlock state and time | `ISteamUserStats/GetPlayerAchievements/v1` |
| Global rarity | `ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2` |
| Incremental hints | `IPlayerService/GetRecentlyPlayedGames/v1`, plus `rtime_last_played` from `GetOwnedGames` |

### Account linking (OpenID 2.0)

The browser is sent to Steam's sign-in page with `openid.return_to` set to the instance's callback
URL plus a single-use `state`. The assertion Steam sends back is accepted only when:

1. it is a positive assertion (`openid.mode=id_res`) from `https://steamcommunity.com/openid/login`;
2. `openid.return_to` and `state` match the linking request that the instance stored;
3. `openid.claimed_id` equals `openid.identity` and is `https://steamcommunity.com/openid/id/<SteamID64>`;
4. the signature covers `op_endpoint`, `claimed_id`, `identity`, `return_to`, `response_nonce`
   and `assoc_handle`, and no parameter appears twice;
5. Steam confirms it with `openid.mode=check_authentication` (`is_valid:true`), which also refuses
   replayed nonces.

Nothing secret is stored: the SteamID64 is public, and data is read with the instance key.

The callback URL is `<AH_PUBLIC_URL>/accounts/link/steam/callback`. The web UI forwards its query
string to the API, which checks the state against the link request stored for the signed-in user
(single use, 10 minutes) before the adapter verifies the assertion with Steam.

### Capabilities

Profile, Library, Playtime, AchievementSchema, AchievementProgress, UnlockTimestamps,
HiddenAchievements, GlobalRarity. **Not** AchievementPoints, TrophyGrades, HardcoreMode or
RecentUnlocks.

### Limitations

* **Privacy**: library and achievement data are returned only when the user's profile and "Game
  details" are public. Otherwise the adapter returns `PrivateProfile` and the UI explains how to
  change the setting.
* **Hidden achievements**: the schema marks them `hidden` and withholds their descriptions, and
  `GetPlayerAchievements` returns an empty description for them, **even after they are unlocked**
  (verified on live data in M3a). Their description is therefore `Field::Unavailable`. It is
  never guessed or taken from other sites.
* **Unlock timestamps**: `unlocktime = 0` on an achieved achievement means the time is unknown
  (`Field::Unavailable`), not 1970-01-01.
* **No points**: Steam achievements have no score, so `score` is `Unsupported`.
* **Games without stats**: `GetPlayerAchievements` returns an error for apps without achievements.
  These are recorded as games with zero achievements, not as sync failures.
* **No unlock feed**: incremental sync relies on last-played and playtime changes, with a periodic
  full sync to repair drift.
* **Images**: icon and header URL patterns on Steam's CDN are not part of the documented Web API.
  They are treated as best-effort and fall back to a placeholder.
* **Language**: names and descriptions are requested in the account's language (`l` parameter,
  for example `italian`), with English as the fallback.
* **Invalid key**: Steam answers `401` or `403` (an HTML page) when the instance key is wrong or
  revoked. This is reported as `NotConfigured`: the operator has to act, not the user.
* **Bundles**: some apps bundle several games (for example Kingdom Hearts HD 1.5+2.5 ReMIX). These
  are handled by collection mappings, not by the adapter.

## 5. RetroAchievements

**Status: In development (M4).** The adapter (`ah-provider-retroachievements`, 4a), linking by
username (4b) and synchronization with playtime, awards and the unlock feed (4c) are
implemented. The interface (4d) follows.

| Item | Details |
|------|---------|
| Documentation | <https://api-docs.retroachievements.org/>; field meanings verified in the API sources of RAWeb |
| Base URL | `https://retroachievements.org/API/API_<Name>.php` |
| Authentication | Web API key in the `y` query parameter. Each RetroAchievements user has a key in their control panel. The instance operator configures one (`RA_WEB_API_KEY`). An account may carry its own key, stored encrypted: the adapter then uses it, and a rejected own key asks the user to act instead of the operator. |
| User identity | The `u` parameter accepts a username or a ULID. Usernames can change, so the adapter resolves the **ULID** once at link time and stores it as the external account ID; every later call uses the ULID. |
| Account linking | A form on Connected Accounts: the username, and optionally the user's own web API key. The adapter resolves the profile and ULID, with the user's key when given (which also checks the key). Profiles are public, so this is a *public profile link*: it reads public data and does not prove ownership, and the UI says so. The own-key input appears only when the instance has an encryption key (`AH_ENCRYPTION_KEY`); linking again without a key removes the stored one. |
| Media | The API returns site-relative paths (`/Images/…`, `/Badge/…`, `/UserPic/…`), served from `https://media.retroachievements.org/` (verified). Badges have a locked variant (`_lock`). Other paths are dropped. |
| Times | Unlock and play times come as `YYYY-MM-DD HH:MM:SS` in **UTC** (RAWeb stores and formats UTC); award times as ISO 8601. |
| Rate limit | No published limit was found in the API documentation, but the API does answer `429`, without `Retry-After`, to requests sent back to back (observed in 4b). Conservative default: 1 request/second, exponential backoff on `429` (honouring `Retry-After` when present) and `5xx`. |

### Endpoints

| Purpose | Endpoint | Notes |
|---------|----------|-------|
| Profile and linking | `API_GetUserProfile` | ULID, display name, avatar, `TotalPoints` (hardcore), `TotalSoftcorePoints`, `TotalTruePoints` (RetroPoints). Unknown users: `404` |
| Library and progress | `API_GetUserCompletionProgress` | Paginated (`c` up to 500, `o` offset), most recent unlock first. `MaxPossible`, `NumAwarded` (either mode, despite the source comment saying casual: verified on live data), `NumAwardedHardcore`, `HighestAwardKind` (`mastered`, `completed`, `beaten-hardcore`, `beaten-softcore` or null) and `HighestAwardDate` (ISO 8601). Unknown users: an empty list |
| Last play time | `API_GetUserRecentlyPlayedGames` | The 50 most recently played games (`LastPlayed`). Older games have no known last play time |
| Achievements and unlocks | `API_GetGameInfoAndUserProgress` | Achievements keyed by ID: `Points`, `TrueRatio`, `BadgeName`, `Type` (the live API sends `Type`; the documentation shows `type`), `DisplayOrder`, `NumAwarded`, and `DateEarned` / `DateEarnedHardcore` for earned ones. `NumDistinctPlayers` for rarity. `UserTotalPlaytime` in **seconds**. Award fields only with `a=1` (the library has them already). Unknown games or users: `[]` |
| Incremental | `API_GetAchievementsEarnedBetween` | Unlocks between two Unix times, with `HardcoreMode` |
| Health | `API_GetConsoleIDs` | A small list; needs the instance key |

### Mapping

* A hardcore unlock is also an unlock: RetroAchievements sets `DateEarned` in both modes. The
  adapter returns a `standard` unlock for every earned achievement and a `hardcore` unlock for
  those earned in hardcore.
* Global rarity: `NumAwarded` over `NumDistinctPlayers`.
* Achievement type: `progression`, `win_condition` and `missable` map to the domain categories;
  no type is `Unavailable`.
* RetroAchievements shows every achievement with its description: there are no hidden
  achievements (`Unsupported`) and no trophy grades.
* RetroPoints of each achievement are kept in its metadata until the interface shows them (4d).
* Playtime: `UserTotalPlaytime` (seconds) from the game snapshot, rounded to the nearest minute.
  The library entry reports playtime as `Unsupported`, and the core takes the snapshot's value.
* Last play time: only the 50 most recently played games have one. Older games keep the last
  play time already stored; a game never seen among them has none (not "never played": it has
  playtime).
* Completion award: the highest one, from the library (`HighestAwardKind`, `HighestAwardDate`),
  as `beaten_softcore`, `beaten_hardcore`, `completed` or `mastered`. An unknown kind is left out
  rather than guessed. RetroAchievements can take an award back (for example when a set gains
  achievements), so the stored award follows the library.

### Capabilities

Profile, Library, Playtime, AchievementSchema, AchievementProgress, UnlockTimestamps,
AchievementPoints, GlobalRarity, HardcoreMode, CompletionAwards, RecentUnlocks. **Not**
HiddenAchievements or TrophyGrades.

### Incremental synchronization

An incremental run reads the library, then the unlocks since the last synchronization (with a
one-hour margin) from `API_GetAchievementsEarnedBetween`. It fetches the achievements of the games
that are new, whose counts, award or last play time changed, or that appear in the unlock feed
(which also catches an achievement earned again in hardcore mode, which changes no count in the
library). A weekly full run repairs anything missed.

### Metrics

Three separate metrics, never summed with each other or with other providers:

* `retroachievements:points`: an achievement's `Points`; the account total is the hardcore
  points (`TotalPoints`).
* `retroachievements:softcore-points`: the account's points earned in softcore
  (`TotalSoftcorePoints`).
* `retroachievements:retropoints`: RetroPoints (`TotalTruePoints`; per achievement `TrueRatio`).

Softcore and hardcore are separate unlock **variants** of the same achievement. Completion
percentages are computed and shown per variant.

### Limitations

* `DateEarned` and `DateEarnedHardcore` appear only for achievements the user earned. A locked
  achievement has no date, which is the expected state, not missing data.
* Achievement types are optional (`progression`, `win_condition`, `missable`, or none).
* The last play time is known only for the 50 most recently played games.
* The operator's web API key is a credential tied to their RetroAchievements account: keep it in
  `.env`, never in the repository.

## 6. PlayStation Network

**Status: Unavailable.** No adapter is shipped. A descriptor explains the situation in the UI.

Findings:

* Sony does not publish a public developer API for reading a user's trophies, profile or game
  library. Official access appears to be limited to partners under agreement. No public sign-up was
  found.
* Community libraries such as `psn-api` (JavaScript) and PSNAWP (Python) are actively maintained,
  but they call **undocumented private endpoints** and authenticate with an **NPSSO token** that the
  user copies from a signed-in browser session. That token is effectively a session credential for
  the PlayStation account.
* Third-party aggregators (for example PSN Leaderboard's API) are built on the same unofficial
  access and cover only part of the platforms. PSNProfiles and Exophase do not offer a public API.

Decision: using these approaches would break the legitimacy policy (undocumented API, collection of
a session credential, no authorization from Sony). The integration stays **Unavailable**.

Re-evaluation triggers (tracked in M7):

* Sony publishes a public or partner API that an open-source, self-hosted app may use.
* A user-initiated **import of the user's own data export** becomes possible. Whether Sony's
  personal data download includes trophy data has **not been verified**. It is a research item,
  not a plan.

What the architecture already supports for a future adapter: `TrophyGrade`
(bronze/silver/gold/platinum), `CompletionAwards` (platinum), hidden trophies through
`Field<bool>`, and trophy counts per grade instead of a numeric score.

## 7. Xbox Network

**Status: Unavailable (feasibility review in M7).** No adapter is shipped.

Findings:

* Microsoft documents a web sign-in flow, "Xbox services sign-in for title websites":
  * a Microsoft Entra app registration (personal Microsoft accounts);
  * OAuth with the `XboxLive.signin` scope (plus optional `XboxLive.offline_access`);
  * a user token from `user.auth.xboxlive.com`, then an XSTS token from `xsts.auth.xboxlive.com`
    for a relying party.

  Sources: <https://learn.microsoft.com/en-us/gaming/gdk/docs/services/fundamentals/s2s-auth-calls/service-authentication/live-website-authentication>
  (archived; current docs at docs.xbox.com).
* The Xbox services REST reference documents achievement endpoints
  (`achievements.xboxlive.com`) that expose Gamerscore and unlock state.
* The documentation is written for **title websites**: websites that belong to a game in the Xbox
  ecosystem. It does not say whether an unrelated third-party app may use the flow. It also does not
  give a relying party for such apps. The XSTS step uses a sandbox and relying party that are
  normally configured for a title.
* Community tools often authenticate with the **client ID of Microsoft's own Xbox apps**. That is
  impersonation, and it is rejected by the legitimacy policy.
* Unaffiliated proxy services (for example OpenXBL) would route users' Xbox tokens through a third
  party. They are rejected for privacy reasons.

Decision: the integration stays **Unavailable** until eligibility is confirmed, either by a
published Microsoft policy or by direct confirmation through the Xbox developer programs. If it is
confirmed, the adapter would:

* require the instance operator to register their **own** Entra application;
* store refresh tokens encrypted (never passwords);
* expose `xbox:gamerscore` as its own metric;
* map secret achievements to `is_secret`, and rarity where available.

## 8. Other providers

| Provider | Findings | Status |
|----------|----------|--------|
| GOG | No official public API for user achievements. The endpoints GOG Galaxy uses are documented only by the community (unofficial). | Unavailable |
| Epic Games | Epic Online Services has an Achievements interface for **game developers**, scoped to their own product and players. No API covers a user's achievements across the Epic Games Store. | Unavailable |
| Ubisoft Connect | No public API. | Unavailable |
| EA app | No public API. | Unavailable |
| Nintendo | Nintendo platforms have no achievement system and no public API. | Unavailable |

Candidates worth evaluating later (not committed):

* **Battle.net**: Blizzard publishes official, OAuth-based APIs. They may expose per-game
  achievement data (for example World of Warcraft). Scope and terms are unverified.

New provider proposals use the "Provider request" issue template. The template asks for links to
official documentation and terms before any code is written.

## 9. Adding a provider (checklist)

1. Open a "Provider request" issue with documentation and terms links. A maintainer confirms the
   proposal passes the legitimacy policy (§2).
2. Add a section to this document: status, authentication, endpoints, capabilities, metrics,
   limitations and sources.
3. Create `crates/providers/<id>` depending only on `ah-provider-sdk`.
4. Implement `GamingProvider`, declaring **only** the capabilities that are really implemented, and
   the instance settings it needs (`with_secret_setting`). Document them in `.env.example`. Read
   instance secrets through `ProviderSettingsService::instance_secret`, and store user credentials
   only through `CredentialVault`.
5. Add fixture-based unit tests and pass the shared contract suite.
6. Register the adapter in the composition root (`crates/api/src/catalog.rs`) in place of its
   descriptor-only entry, behind configuration (disabled when the instance key is missing).
7. Add the provider's identity colour in `web/src/lib/providers.ts`. Everything else the UI shows
   comes from the API catalog.
8. Move the status to **Available** in this file, the README and the UI only after the adapter is
   verified against the live API.
