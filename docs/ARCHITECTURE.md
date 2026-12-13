# AchievementHub Architecture

> Status: **Milestone 1 (Foundation)**. This document describes the target architecture and marks
> what is implemented today. Sections tagged _(planned, M<n>)_ describe design decisions that later
> milestones implement. Provider-specific details live in
> [`PROVIDER_INTEGRATION.md`](PROVIDER_INTEGRATION.md).

## 1. Purpose and scope

AchievementHub is a self-hostable, provider-agnostic platform that aggregates a player's achievements
and trophies from several gaming services into one profile. It is **not** a Steam tracker with
extras. The core knows nothing about any specific provider. Steam, RetroAchievements and future
services plug in as independent adapters.

### Requirements that shape the architecture

| # | Requirement | Architectural consequence |
|---|-------------|---------------------------|
| R1 | Add providers without changing the core | Provider Adapter pattern behind a stable contract (`GamingProvider`) and a registry |
| R2 | Providers expose different data | Capability discovery; explicit `Field<T>` states instead of nulls or defaults |
| R3 | Never invent data | "Unavailable", "unsupported" and "not synced" are distinct, typed states |
| R4 | Metrics are not comparable across providers | `ScoreKind` is namespaced per provider; there is no API that sums kinds |
| R5 | A failing provider must not affect others | Per-provider sync jobs, rate limiters, circuit breakers and error isolation |
| R6 | The same game on several platforms | Canonical `Game` linked to many `ProviderGame`s; achievements never merged |
| R7 | Collections that bundle several games | Versioned, provider-independent collection mappings (YAML/JSON) |
| R8 | Secure handling of third-party credentials | No gaming passwords stored, encrypted credentials, server-only secrets |
| R9 | Self-hostable on a NAS or home server | One API binary, PostgreSQL as the only stateful dependency, Docker Compose |
| R10 | Legitimate integrations only | Provider legitimacy policy (see `PROVIDER_INTEGRATION.md` §2) |

## 2. Guiding principles

1. **The domain is universal.** No table, type or endpoint is shaped after one provider's API.
   Provider-specific data lives in adapters and in a namespaced `provider_metadata` JSON column.
2. **Absence has a reason.** Every optional provider-sourced value is a `Field<T>`:
   `Available(value)`, `Unavailable`, `Unsupported` or `NotSynced`. The UI shows the reason; it never
   shows a fabricated zero or an empty string.
3. **Metrics stay separate.** Xbox Gamerscore, RetroAchievements points and RetroPoints, and
   PlayStation trophy grades are distinct metrics. Achievement *counts* and *completion
   percentages* are the only cross-provider aggregates, because they mean the same thing everywhere.
4. **Isolation by default.** Each provider syncs, fails, retries and is rate-limited on its own.
5. **Legitimate access only.** Only documented APIs, user-authorized flows (OpenID, OAuth) and
   provider-issued API keys. No scraping, no session-cookie harvesting, no impersonation of another
   app's client ID.
6. **Self-hosting first.** Sensible defaults, a single `docker compose up`, no external SaaS required.

## 3. System context

```mermaid
flowchart LR
    player([Player]) -->|browser| web[AchievementHub Web<br/>Next.js]
    web -->|internal HTTP| api[AchievementHub API<br/>Rust / Axum]
    api --> db[(PostgreSQL)]
    api -->|Steam Web API + OpenID| steam[Steam]
    api -->|RetroAchievements Web API| ra[RetroAchievements]
    api -.->|unavailable, see provider docs| psn[PlayStation Network]
    api -.->|unavailable, see provider docs| xbox[Xbox Network]
```

## 4. Containers

| Container | Technology | Responsibility |
|-----------|------------|----------------|
| `web` | Next.js (App Router), React, TypeScript, Tailwind CSS, shadcn/ui, Recharts | UI, server-side rendering, backend-for-frontend (BFF) proxy to the API |
| `api` | Rust stable, Tokio, Axum, SQLx, Utoipa | REST API, authentication, sync scheduler and workers, provider adapters |
| `postgres` | PostgreSQL 17 | All persistent state, including the job queue |

The API binary runs the HTTP server, the scheduler and the sync workers in one process by default.
This keeps self-hosting simple. The roles are separate modules, so a later deployment can run
`api` and `worker` replicas independently without a redesign.

The browser only talks to `web`. `web` forwards API calls server-side, so the API is not exposed
publicly, session cookies stay first-party and no provider credential ever reaches browser code.

## 5. Rust workspace

```
crates/
├── domain/          ah-domain          Pure domain model. No I/O, no async, no frameworks.
├── application/     ah-application     Use cases and ports (traits) the use cases depend on.
├── infrastructure/  ah-infrastructure  Adapters for ports: PostgreSQL, config, telemetry, crypto.
├── api/             ah-api             Presentation: Axum routes, DTOs, OpenAPI, composition root.
├── provider-sdk/    ah-provider-sdk    Provider contract, capabilities, provider DTOs, contract checks.
└── provider-steam/  ah-provider-steam  Steam adapter (M3). One crate per provider adapter.
```

### Dependency rules

```mermaid
flowchart TD
    api[ah-api<br/>presentation + composition root] --> app[ah-application]
    api --> infra[ah-infrastructure]
    infra --> app
    app --> domain[ah-domain]
    app --> sdk[ah-provider-sdk]
    sdk --> domain
    steam[ah-provider-steam] --> sdk
    ra[ah-provider-retroachievements] --> sdk
    api --> steam
    api --> ra
```

* `ah-domain` depends on nothing but `serde` and `thiserror`.
* `ah-application` defines **ports** (repository traits, `HealthProbe`, clock, credential vault,
  job queue) and never imports SQLx, Axum or Reqwest.
* `ah-infrastructure` implements the ports. It is the only crate that talks to PostgreSQL.
* Provider adapters depend only on `ah-provider-sdk`. They cannot reach the database or other
  providers. They receive an HTTP client and credentials and return provider DTOs.
* `ah-api` is the composition root. It wires concrete adapters into use cases and is the only
  crate that knows every other crate.

### Implemented in Milestone 1

* `ah-domain`: `Field<T>` (availability semantics), `ProviderId`, `ScoreKind` / `Score` /
  `ScoreTotals` (non-comparable metrics). All are unit-tested.
* `ah-application`: `HealthProbe` port and `SystemStatusService` (readiness aggregation with
  per-probe timeouts).
* `ah-infrastructure`: environment-based `Settings` with validation and secret redaction,
  PostgreSQL pool with startup retry, embedded SQLx migrator, `PostgresHealthProbe`, tracing setup
  (pretty or JSON).
* `ah-api`: Axum server with graceful shutdown, `/health/live`, `/health/ready`,
  `/api-docs/openapi.json`, request IDs, structured request tracing, security headers and CORS.

### Implemented in Milestone 2a (provider architecture)

* `ah-domain`: `TrophyGrade`, `AchievementCategory`, `UnlockVariant` (standard and hardcore) and
  a validated `Percentage`.
* `ah-provider-sdk`: `ProviderDescriptor`, `IntegrationStatus`, `AuthMethod`, `Capability` and
  `CapabilitySet`, `MetricDescriptor`, `RateLimitPolicy`, the `GamingProvider` trait, the provider
  DTOs (`model`), the classified `ProviderError`, and executable contract checks (`contract`).
* `ah-application`: `ProviderRegistry`. It refuses invalid descriptors, duplicates, "available"
  providers without an adapter, and adapters for planned or unavailable providers.
* `ah-api`: the built-in provider catalog (`catalog.rs`), `GET /api/v1/providers` and
  `GET /api/v1/providers/{id}`, and RFC 9457 problem responses, including for unknown routes.
* `web`: the Overview and Connected Accounts pages read the catalog from the API. When the API is
  unreachable they say so instead of showing a hard-coded list.

### Implemented in Milestone 2b (domain model and persistence)

* `ah-domain`: UUIDv7 IDs (`UserId`, `GamingAccountId`, `GameId`, `ProviderGameId`,
  `AchievementId`, `SyncRunId`), provider-assigned IDs (`ExternalAccountId`, `ExternalGameId`,
  `ExternalAchievementId`), and the entities `User`, `GamingAccount`, `Game`, `ProviderGame`,
  `Achievement`, `Unlock`, `GameProgress` (with completion per variant) and `SyncRun` (with
  validated state transitions). `*Record` types hold values as stored; `resolve` rebuilds the
  `Field` states from the provider's `FieldSupport`.
* `ah-application`: repository ports (`UserRepository`, `GamingAccountRepository`,
  `ProgressRepository`, `SyncRunRepository`), `SnapshotService` (runs the contract checks
  before anything is stored) and `ProgressQueries` (library and achievements with explicit
  `Field` states).
* `ah-infrastructure`: the first migration (`migrations/20261209120000_core_schema.sql`) and the
  PostgreSQL repositories. A game snapshot is stored in one transaction.

### Implemented in Milestone 2c (provider configuration and secrets)

* `ah-provider-sdk`: providers declare their instance settings (`InstanceSetting`, for example
  `STEAM_WEB_API_KEY`); the contract checks their names.
* `ah-application`: `ProviderSettingsService` computes each provider's setup from its descriptor,
  the environment and database overrides, and validates overrides (sync interval of at least
  15 minutes, never above a provider's published daily cap). `CredentialVault` stores
  gaming-account credentials encrypted through the `SecretCipher` port.
* `ah-infrastructure`: `AesGcmCipher` (AES-256-GCM, key rotation), encryption keys from the
  environment, `EnvInstanceSettings` (reads only declared variables), the second migration
  (encrypted credential columns, `provider_configurations`) and its repository.
* `ah-api` and `web`: every integrable provider reports its setup on this instance (enabled,
  configured, names of missing settings, never their values).

### Implemented in Milestone 4c (RetroAchievements synchronization)

* `ah-domain`: `AwardKind` (`beaten_softcore`, `beaten_hardcore`, `completed`, `mastered`) and
  `CompletionAward`; the highest award is part of a game's progress, under the CompletionAwards
  capability.
* `ah-provider-sdk`: library entries carry `completion_award`; game snapshots carry
  `playtime_minutes` for providers that report playtime per game. `check_game_summary` checks
  library entries against the capabilities.
* `ah-application`: the snapshot service takes the snapshot's playtime when the library has none,
  and checks the library entry; the engine selects incremental games by counts, award and the
  unlock feed (see *Synchronization* below).
* `ah-infrastructure`: the sixth migration (`completion_award`, `completion_award_at` on
  `game_progress`); a playtime or last-played time the provider stops reporting is kept.
* `ah-provider-retroachievements`: Playtime and CompletionAwards; the achievement type is read
  from `Type`, as the live API sends it.
* `ah-api`: games report `hardcore_unlocked` and `completion_award`, for the interface (4d).

### Implemented in Milestone 4b (linking with a form)

* `ah-provider-sdk`: descriptors declare a `link_form` (`LinkField`: name, label, description,
  secret, required) when accounts are linked with a form rather than a sign-in redirect; the
  contract requires one for integrated providers without a redirect, and checks the inputs.
* `ah-application`: `LinkingService::link_with_form` keeps the declared inputs, drops empty ones,
  checks the required ones, and lets the adapter look the account up. Unknown accounts and
  rejected keys get their own errors. Optional secret inputs are offered only when the
  `SecretCipher` is configured, and required ones make `AH_ENCRYPTION_KEY` a missing setting. The
  stored credential is always the one of the latest link (linking again without a key removes
  it), and a new account whose key cannot be stored is removed again. Form links share the limit
  of 20 link attempts per hour per user.
* `ah-provider-retroachievements`: the form (username, optional own web API key). An own key is
  checked by reading the profile with it, then kept as the account's credential.
* `ah-api`: `POST /api/v1/me/accounts/link/{provider}/form`; the provider setup reports
  `link_method` (`redirect` or `form`) and `link_form`. Values are never echoed or logged.
* `web`: the form on the provider's card in Connected Accounts (keys in password inputs), and
  public-profile accounts labelled as not verified.

### Implemented in Milestone 4a (RetroAchievements adapter)

* `ah-provider-retroachievements`: the official Web API with a web API key (the instance's, or an
  account's own): profile with point totals, library across pages with the last play time of
  recent games, achievements with softcore and hardcore unlocks, rarity and categories, and the
  unlocks between two dates for incremental sync. Users are addressed by ULID.
* Linking by username as a public profile is implemented in the adapter; the core kept
  RetroAchievements unlinkable until linking with a form existed (4b).
* The descriptor moved from the API catalog into the adapter; RetroAchievements is
  **In development**.
* Tests against fictitious fixtures served by a local fake API, contract checks, and an ignored
  live smoke test that runs only with a developer's own key.

### Implemented ahead of Milestone 4: bundled collection mappings (part of M6)

* `ah-domain`: `CollectionMapping`, `CollectionGame`, `MappingStatus` (`draft`, `confirmed`) and
  their validation (keys, semantic version, at least two games, no achievement assigned twice,
  `other` reserved).
* `ah-application`: `CollectionCatalog` (validated mappings, one per provider game) and `split`,
  which counts each game's achievements and unlocks, keeps unclaimed achievements as "other
  achievements" and counts stale IDs. `ProgressQueries::user_game` returns the split of a
  synchronized collection; the library and the totals keep the collection as one game.
* `ah-infrastructure`: `collections::bundled` parses the JSON files of `mappings/`, compiled into
  the binary; the API refuses to start with an invalid mapping.
* `ah-api`: `GET /api/v1/me/games` marks a collection with a `collection` object (mapping,
  status, number of games); the game detail lists the parts and each achievement's `part`.
* `web`: My Games shows a collection as one game ("Collection · 3 games"); its page lists the
  games of the collection (`?part=<key>` selects one) and groups the achievements by game.
* Four Steam mappings: Crash Bandicoot N. Sane Trilogy (confirmed), Spyro Reignited Trilogy,
  Kingdom Hearts HD 1.5+2.5 ReMIX and 2.8 Final Chapter Prologue (drafts).

### Implemented in Milestone 3d (Steam data in the UI)

* `ah-application`: `ProgressQueries` gained user-level reads: `user_library`, `user_game` (only the
  owner's accounts) and `summary` (totals over synchronized games, latest unlocks with a known time
  through the new `ProgressRepository::recent_unlocks`).
* `ah-api`: `GET /api/v1/me/summary`, `GET /api/v1/me/games` (`sort`: recent, title, completion,
  playtime; `provider`) and `GET /api/v1/me/accounts/{account_id}/games/{game_id}`. Optional values
  are `Field` objects; the completion percentage is computed only for games with achievements.
* `web`: Overview totals and latest unlocks, My Games (sortable) and `/games/{account}/{game}` with
  the game's achievements (filter all, unlocked, locked). Provider images are shown from the
  provider's CDN, https only, without a referrer.
* Steam is **Available**.

### Implemented in Milestone 3c (sync engine)

* `ah-provider-sdk`: `RequestBudget`, which adapters acquire before every HTTP request
  (`AccountContext::budget`); `Unlimited` for one-off calls. The Steam adapter acquires it for
  each of its Web API requests.
* `ah-application`: `sync::SyncEngine` (runs one job: full or incremental, per-game transactions,
  partial runs, account status, backoff), `sync::limits` (`ProviderLimiter`, `RunBudget`,
  `CircuitBreaker`, `backoff`), `SyncScheduler`, `SyncService` (manual sync, status, history),
  `run_worker` and `run_scheduler`, and the `SyncJobRepository` port.
* `ah-infrastructure`: the fifth migration (`sync_jobs`), `PgSyncJobRepository`,
  `abandon_running` and `latest_full` on the run history, `AH_SYNC_ENABLED` and
  `AH_DEFAULT_LOCALE`.
* `ah-api`: `POST /api/v1/me/accounts/{id}/sync`, `GET /api/v1/me/accounts/{id}/sync-runs`, and
  each account's `sync` state in `GET /api/v1/me/accounts`. The server runs one worker and the
  scheduler in the same process.
* `web`: "Sync now" and the sync state on each linked account (queued, running, waiting to retry,
  last run with counts or the error), refreshed automatically while a job is active.

### Implemented in Milestone 3b (account linking)

* `ah-application`: `LinkingService`. `begin` stores a `LinkAttempt` (user, provider, callback URL,
  SHA-256 of a random 256-bit state, 10-minute expiry) and returns the provider's sign-in URL.
  `complete` takes the attempt once, only for the user who started it, lets the adapter verify
  the provider's answer, then links the account (or refreshes an account the user had already
  linked, which also clears `needs_attention`). Credentials returned by an adapter go to the
  `CredentialVault`. Starting a link is limited to 20 per hour per user.
* `ah-infrastructure`: the fourth migration (`link_attempts`) and its repository; `AH_PUBLIC_URL`.
* `ah-api`: `POST /api/v1/me/accounts/link/{provider}` and `POST .../complete`; the provider setup
  reports `linkable`, and lists `AH_PUBLIC_URL` among the missing settings when a redirecting
  provider needs it.
* `web`: "Link <provider>" on Connected Accounts (a Server Action redirects to the provider), the
  callback route `/accounts/link/<provider>/callback` (forwards the query to the API), and the
  user's linked accounts with an unlink confirmation.

Providers that are In development can be linked as a preview once their adapter exists, so the
integration can be tried end to end before it is declared Available.

### Implemented in Milestone 3a (Steam adapter)

* `ah-provider-steam`: the Steam `GamingProvider`. Steam Web API calls for profile, library,
  achievement schema, player achievements and global rarity, with bodies capped at 16 MiB and
  errors classified without URLs (Steam URLs carry the key). OpenID 2.0 sign-in redirect and
  assertion verification. The Steam descriptor moved here from the API's catalog.
* `ah-provider-sdk`: `LinkResponse::Callback` carries the `LinkRequest` it answers, so adapters
  can check the return URL and state.
* `ah-infrastructure`: `http::provider_client`, the shared outbound client (rustls, HTTPS only,
  no redirects, 10 s connect and 30 s request timeouts, `AchievementHub/<version>` user agent).

### Implemented in Milestone 2d (accounts and security)

* `ah-domain`: `UserRole` (the first user is `admin`), `Session` with its `SessionPolicy` (idle
  and absolute expiry, throttled activity updates) and `AuditEvent`.
* `ah-application`: `AuthService` (registration, sign-in, session resolution, sign-out) over the
  `PasswordHasher` and `SessionTokens` ports, an in-memory token-bucket `RateLimiter`,
  `AccountService` (list and unlink a user's gaming accounts), and the `SessionRepository` and
  `AuditLog` ports. In-memory port implementations for tests sit behind the `testing` feature.
* `ah-infrastructure`: `Argon2Hasher` (Argon2id on the blocking pool, with a dummy hash for
  unknown emails), `RandomSessionTokens` (256 bits from the OS, SHA-256 at rest), the third
  migration (`users.role`, `sessions`, `audit_log`) and its repositories.
* `ah-api`: authentication, `/me` and administration endpoints; extractors for the client
  address, the signed-in user, the administrator and validated JSON bodies.
* `web`: `(auth)` and `(app)` route groups, sign-in and registration with Server Actions, the
  session cookie, `proxy.ts` redirects and `/auth/expired`.

## 6. Domain model

### 6.1 Entities

| Entity | Purpose | Key fields |
|--------|---------|-----------|
| `User` | An AchievementHub account | id, email, display name, password hash (Argon2id), created/disabled timestamps |
| `GamingProvider` | A provider known to the code base (registry entry, not a table) | `ProviderId`, display name, integration status, capabilities, auth methods, metrics |
| `ProviderConfiguration` | Instance-level settings of a provider | provider id, enabled flag, sync interval, rate-limit overrides, encrypted instance secrets |
| `GamingAccount` | A user's linked account on a provider | user, provider, external account id, display name, avatar, link method, encrypted credentials, status |
| `Game` | Canonical, provider-independent game ("The Witcher 3") | id, title, normalized title, cover, external identifiers |
| `ProviderGame` | A game as one provider knows it | provider, provider game id, title, description, cover/icon, platform, metadata, optional link to `Game` |
| `Achievement` | Definition of one achievement or trophy on one `ProviderGame` | provider achievement id, name, description, icons, secret flag, points + score kind, trophy grade, category, rarity, display order |
| `UserAchievement` | A gaming account's unlock of an achievement | account, achievement, variant (`standard`/`hardcore`), unlocked-at |
| `GameProgress` | Per account, per provider game summary | owned, playtime, totals, unlocked counts, provider award (mastered, platinum…), synced-at |
| `GameCollection` | A logical grouping of one provider game into sub-games | provider game, slug, version, source (bundled, user, imported) |
| `CollectionGame` | One sub-game inside a collection | collection, slug, title, order, optional link to `Game` |
| `AchievementMapping` | Assignment of an achievement to a `CollectionGame` | collection game, provider achievement id, source (file, user override) |
| `SyncHistory` | One sync run of one gaming account | trigger, mode, status, timings, counters, classified error |

### 6.2 Relational model _(core tables implemented in M2b)_

```mermaid
erDiagram
    users ||--o{ sessions : has
    users ||--o{ gaming_accounts : links
    provider_configurations ||--o{ gaming_accounts : configures
    games ||--o{ provider_games : "is released as"
    games ||--o{ game_external_ids : "identified by"
    provider_games ||--o{ achievements : defines
    gaming_accounts ||--o{ game_progress : tracks
    provider_games ||--o{ game_progress : "progress on"
    gaming_accounts ||--o{ user_achievements : unlocks
    achievements ||--o{ user_achievements : "unlocked as"
    provider_games ||--o{ collections : "split into"
    collections ||--o{ collection_games : contains
    collection_games ||--o{ achievement_mappings : groups
    gaming_accounts ||--o{ sync_runs : "synced by"
    users ||--o{ audit_log : "acts in"
```

Implemented: `users`, `gaming_accounts` (with encrypted credential columns), `games`,
`provider_games`, `achievements`, `user_achievements`, `game_progress`, `sync_runs` (M2b) and
`provider_configurations` (M2c). Still planned: `sessions` and `audit_log` (M2d),
`game_external_ids` (M5) and the collection tables (M6). Bundled collection mappings need no
table: they are files compiled into the binary (see §10); the tables arrive with user mappings.

Notes:

* `provider_games` is unique on `(provider_id, external_game_id)`. `achievements` is unique on
  `(provider_game_id, external_achievement_id)`. Provider identifiers are stored as `TEXT`, because
  Steam uses numeric app IDs, RetroAchievements numeric game IDs and other services strings.
* `user_achievements` stores **unlocks only**: a row means "unlocked" (with a nullable timestamp).
  "Locked" is derived: the achievement exists in a synced schema and there is no unlock row. "Not
  synced" is derived from `game_progress.synced_at IS NULL`. This keeps the three states distinct
  without sentinel values.
* RetroAchievements hardcore unlocks are stored as a second row with `variant = 'hardcore'`. Other
  providers only use `standard`. No provider-specific columns are needed.
* `game_progress.completion_award` holds the highest completion award (`beaten_softcore`,
  `beaten_hardcore`, `completed`, `mastered`) and `completion_award_at` its time (M4c). Both are
  `NULL` while the player has none.
* `score_value` is always paired with `score_kind` (for example `retroachievements:points`). A
  `NULL` score kind means the provider has no points for that achievement.
* The catalog (`provider_games`, `achievements`) is shared by every account; unlocks and progress
  are per account. Unlinking an account deletes its unlocks, progress and sync history, never the
  catalog.
* Achievements a provider stops listing get `removed_at` instead of being deleted, so earlier
  unlocks stay as history. Unlocks that disappear for achievements that are still listed (for
  example after a reset on the provider) are removed.
* A partial unique index allows only one `running` sync per account. This is the database-level
  guarantee against duplicate provider calls.
* Timestamps are stored with microsecond precision (PostgreSQL `TIMESTAMPTZ`). Code that compares
  in-memory values with stored ones must use microsecond-precision times; the sync engine (M3)
  will provide a clock that does this.
* `provider_metadata JSONB` keeps adapter-specific extras (for example RetroAchievements'
  `TrueRatio` or Steam's API name). The core never interprets it, and it is never shown as data the
  provider did not send.

### 6.3 Availability semantics: `Field<T>` (implemented)

```rust
pub enum Field<T> {
    Available(T), // the provider supplied a value
    Unavailable,  // supported and synced, but no value for this item
    Unsupported,  // the provider never exposes this kind of data
    NotSynced,    // supported, not fetched yet
}
```

`Field::resolve(supported, synced, value)` turns storage (a nullable column, the provider's
capabilities and a sync timestamp) back into the semantic state. Over the API it serializes as
`{"status": "available", "value": ...}` or `{"status": "unsupported"}`, so the frontend can say
*why* a value is missing (for example "Steam does not provide achievement points").

Examples:

| Value | Steam | RetroAchievements |
|-------|-------|-------------------|
| Achievement points | `Unsupported` | `Available(25)` |
| Unlock time of an achievement unlocked before Steam recorded timestamps | `Unavailable` | n/a |
| Description of a hidden achievement withheld by the provider | `Unavailable` | n/a (no hidden achievements) |
| Hardcore unlock | `Unsupported` | `Available(...)` or `Unavailable` |
| Anything for a game added but not yet synced | `NotSynced` | `NotSynced` |

### 6.4 Metrics (implemented)

`ScoreKind` is a provider-namespaced metric identifier (`xbox:gamerscore`,
`retroachievements:points`, `retroachievements:retropoints`). `Score::checked_add` refuses to add
different kinds, and `ScoreTotals` keeps one total per kind. **There is deliberately no function
that returns a single "total score".** Cross-provider statistics use achievement counts, completion
percentages, completed-game counts and unlock timelines.

PlayStation trophy grades are categorical counts (bronze/silver/gold/platinum), not a score, and are
modelled as `TrophyGrade` on the achievement.

## 7. Provider abstraction _(implemented in M2a; adapters arrive in M3 and M4)_

Summary. See [`PROVIDER_INTEGRATION.md`](PROVIDER_INTEGRATION.md) for the full contract.

* `ProviderDescriptor` holds static metadata: id, name, integration status (`available`,
  `in_development`, `planned`, `unavailable`), auth methods, capability set, metrics and rate-limit
  policy. The registry lists *every* known provider, including unavailable ones, so the UI can
  explain why PlayStation is not connectable. Unavailable providers have a descriptor but **no
  adapter**. Nothing pretends to fetch data.
* `GamingProvider` is the async trait each adapter implements. Methods are capability-gated, and
  the sync engine checks the capability set before calling a method.
* `ProviderError` is classified (`Unauthorized`, `PrivateProfile`, `RateLimited`, `Unavailable`,
  `InvalidResponse`, `Unsupported`, …) so the core can decide between retrying, backing off, or
  asking the user to re-link, without knowing the provider.
* Each provider has its own health state, rate limiter, circuit breaker and configuration.

## 8. Synchronization engine _(implemented in M3c)_

```mermaid
sequenceDiagram
    participant S as Scheduler
    participant Q as jobs (PostgreSQL)
    participant W as Worker
    participant R as Rate limiter / breaker (per provider)
    participant P as Provider adapter
    participant DB as Repositories
    S->>Q: enqueue sync(account) with dedupe key
    W->>Q: claim job (FOR UPDATE SKIP LOCKED)
    W->>R: acquire permit
    R-->>W: permit, or "provider down: reschedule"
    W->>P: fetch_library / fetch_game_achievements
    P-->>W: provider DTOs or classified error
    W->>DB: upsert games, achievements, unlocks, progress (one transaction per game)
    W->>Q: complete / retry with backoff / fail
    W->>DB: write sync_runs entry
```

* **Queue**: the `sync_jobs` table, claimed with `SELECT … FOR UPDATE SKIP LOCKED`. No Redis or
  broker is needed, which matters for NAS deployments. A claimed job holds a 15-minute lease that
  the worker renews after every game; a worker that dies leaves the lease to expire, and the next
  claim picks the job up again (closing its `running` run as `interrupted`).
* **No duplicate calls**: one job per account (`uq_sync_jobs_account`). Another "sync now" joins the
  existing job: a queued one moves earlier and becomes manual, a running one is left alone. At most
  one run per account runs at a time (`uq_sync_runs_one_running`).
* **Manual and scheduled**: `POST /api/v1/me/accounts/{id}/sync` queues a manual job and wakes the
  worker. Every minute the scheduler queues the active accounts of usable providers with no run
  started within the provider's interval (default 6 hours, configurable per provider by the
  administrator). A failed run counts too, so a failing account is not retried every minute.
* **Incremental**: the first run of an account is full, and so is any run a week after the last
  full one that stored data; the others are incremental. An incremental run fetches the library
  and then only the games that are new, never synchronized, or whose library entry differs from
  what is stored: playtime or last-played time (Steam's `rtime_last_played`), achievement counts,
  or the completion award. Values the library does not report are not compared. Providers with
  an unlock feed (RetroAchievements) are also asked, through `fetch_unlocks_since`, for the games
  with unlocks since the last synchronization, with a one-hour margin.
* **Request budget**: every HTTP request an adapter sends goes through the run's
  `RequestBudget`: the provider's token bucket (for Steam 1 request per second) and daily cap
  (100,000; reached, it fails with `RateLimited` until midnight UTC). The run counts the calls
  (`api_calls`). Limits live in the process and reset on restart (decision D12).
* **Retry with exponential backoff and full jitter**:
  `delay = random(0, min(1 hour, 30 s × 2^(attempt-1)))`, at least one second, never earlier than
  `Retry-After`. Only transient errors (`RateLimited`, `Unavailable`) are retried, at most 5
  claims. `Unauthorized` and `PrivateProfile` mark the account as `needs_attention` instead.
* **Isolation**: a circuit breaker per provider opens after 5 consecutive transient failures for
  5 minutes. While it is open, jobs for that provider are rescheduled without calling it, and every
  other provider keeps syncing.
* **Shutdown**: the worker stops between two games; the job goes back to the queue.
* **Partial success**: a game that fails does not roll back other games. The run ends as `partial`
  with per-game errors recorded.
* **History**: every run writes `sync_runs` (trigger, mode, status, duration, API calls, counters,
  error kind and a sanitized message).

## 9. Cross-platform game identity _(planned, M5)_

A canonical `Game` groups several `ProviderGame`s. Their achievements stay separate: a Steam
achievement and an Xbox achievement are never merged, even with identical names.

Linking order, from most to least trusted:

1. **Reliable external identifiers.** `game_external_ids` stores identifiers such as Steam app IDs,
   RetroAchievements game IDs and IDs from open catalogues (Wikidata, which is CC0, is the first
   candidate). Two provider games that resolve to the same catalogue entry are linked
   automatically, and the link records its source.
2. **Metadata suggestions.** Normalized title plus release year plus developer produce a
   *suggestion* with a confidence score. Suggestions are never applied automatically.
3. **Manual links.** Users can link, unlink and override, and the result is audited.

Each link stores `source` (`identifier`, `suggestion_accepted`, `manual`), confidence and author, so
a wrong link can be traced and reverted.

## 10. Collection achievement mapping _(bundled mappings implemented; user mappings planned, M6)_

Some provider "games" are bundles. Kingdom Hearts HD 1.5+2.5 ReMIX is a single Steam application
that contains several games. A **collection mapping** splits the achievements of one
`ProviderGame` into logical sub-games, and progress is computed per sub-game.

```json
// mappings/steam/2552430.json (abridged)
{
  "schema": "achievementhub.collection-mapping/v1",
  "id": "kingdom-hearts-hd-1-5-2-5-remix",
  "version": "1.0.0",
  "status": "draft",
  "provider": "steam",
  "provider_game_id": "2552430",
  "title": "KINGDOM HEARTS HD 1.5+2.5 ReMIX",
  "notes": "How the split was established.",
  "games": [
    { "key": "kingdom-hearts-final-mix", "title": "Kingdom Hearts Final Mix", "achievements": ["ACH_001", "..."] },
    { "key": "re-chain-of-memories", "title": "Kingdom Hearts Re:Chain of Memories", "achievements": ["ACH_056", "..."] },
    { "key": "kingdom-hearts-ii-final-mix", "title": "Kingdom Hearts II Final Mix", "achievements": ["ACH_101", "..."] },
    { "key": "birth-by-sleep-final-mix", "title": "Kingdom Hearts Birth by Sleep Final Mix", "achievements": ["ACH_153", "..."] }
  ]
}
```

The format, the bundled mappings and how to contribute one are described in
[`mappings/README.md`](../mappings/README.md).

Rules (implemented):

* Mappings reference **provider achievement IDs** (stable API names), never display names.
* Mappings are provider-independent: the same format works for any provider.
* Validation on load: duplicate keys, duplicate assignments, malformed versions and unknown fields
  are rejected, and the API does not start with an invalid bundled mapping. Mapped IDs the provider
  no longer lists are counted as stale. Achievements that no game claims are shown as the
  collection's "other achievements", never dropped.
* `status`: `draft` (inferred from the achievement list, not reviewed) or `confirmed`; the
  interface says when a split is a draft. Doubtful achievements stay unassigned instead of guessed.
* The game list and the totals show a collection as the provider does, as one game; the split
  appears on the collection's page. Playtime stays the collection's: providers do not report it
  per game.

Planned (M6):

* Precedence: user override > user mapping > bundled or community mapping > "other achievements".
* Versioning of applied mappings: the applied version is stored, upgrades keep user overrides, and
  users can export and share their mappings as files.

## 11. Security architecture

| Concern | Design |
|---------|--------|
| AchievementHub accounts (implemented, M2d) | Email and password. Argon2id (OWASP parameters: 19 MiB, 2 iterations) on the blocking thread pool. Passwords of 12 to 128 characters, no composition rules (NIST SP 800-63B), never equal to the email. The first account is the administrator; registration then closes unless `AH_REGISTRATION_OPEN=true`. Sign-in gives the same answer for unknown emails and wrong passwords, and verifies a dummy hash so that timing does not reveal registered emails. Optional OIDC sign-in later. |
| Sessions (implemented, M2d) | Opaque 256-bit random tokens; only their SHA-256 hash is stored. A new token at every sign-in (no fixation). Idle expiry (7 days) and absolute expiry (30 days); activity is recorded at most every 5 minutes. The API accepts them only as `Authorization: Bearer`. The web server keeps the token in an `HttpOnly`, `SameSite=Lax`, `Secure` cookie (`ah_session`) and forwards it; browser scripts never see it. |
| CSRF (implemented, M2d) | The API reads no cookies, so a cross-site request cannot carry a session to it. In the web server, state changes are Server Actions, which Next.js accepts only when `Origin` matches the host, and the cookie is `SameSite=Lax`. `/auth/expired` (a `GET`) clears the cookie only after the API confirms that the session is invalid, so a link cannot sign anyone out. |
| Account linking (implemented, M3b) | The browser signs in on the provider's own page. The answer is accepted only for the link request that the same user started, once and within 10 minutes (the state is stored as a hash). Another user's link URL therefore cannot attach someone's gaming account to a victim's profile. Refused answers are audited (`gaming_account.link_failed`). |
| Gaming credentials | Gaming **passwords are never requested or stored**. Steam uses OpenID 2.0 (no secret). RetroAchievements uses a public username, with an optional user-provided web API key. OAuth providers would store refresh tokens. |
| Encryption at rest (implemented, M2c) | AES-256-GCM with a key from `AH_ENCRYPTION_KEY` and a random 96-bit nonce per value. The key ID is stored with each ciphertext for rotation. Associated data binds each ciphertext to its gaming account, so it cannot be copied to another row. Without a key, storing credentials is refused. |
| Instance secrets (implemented, M2c) | Provider API keys of the instance come from environment variables that the provider declares. Only declared variables are read. The API reports missing settings by name, never values. |
| Secrets in config (implemented) | Database URL and future keys are held in `secrecy::SecretString` and redacted from `Debug` and logs. Secrets come from environment variables only. |
| Secrets in the API (M2+) | Credential fields are write-only. Responses never include them, and the frontend never receives them. |
| Rate limiting (implemented, M2d, for authentication) | Token buckets in the API process: sign-in 10 per minute per client IP and 5 per 15 minutes per account; registration 5 per hour per client IP. Answers are 429 with `Retry-After`. The client IP is the TCP peer, or the rightmost `X-Forwarded-For` entry when `AH_TRUST_FORWARDED_FOR=true` (set by Docker Compose, where only the web container reaches the API). Next.js adds `X-Forwarded-For` only when the request has none, so without a reverse proxy in front of the web UI a client can choose its per-IP bucket; the per-account limit applies regardless. Sync triggers get limits in M3; outbound per-provider limits come with the sync engine. |
| Input validation (implemented, M2d) | `validator` on request DTOs through `ValidatedJson`: 422 `validation-failed` with messages per field, 400 `malformed-request` for bodies that are not the expected JSON, 415 and 413 (64 KiB limit). Errors never echo submitted values. Typed IDs. |
| Audit log (implemented, M2d) | `audit_log` table: registrations, sign-ins (succeeded, failed with the reason, throttled), sign-outs, provider configuration changes and unlinked gaming accounts, with actor, target, IP and user agent. Never passwords or tokens. A failed write is logged and never blocks the action it records. The administrator reads it at `GET /api/v1/admin/audit-log`. Account linking, credential changes, mapping edits and manual syncs join it in later milestones. |
| HTTP hardening (implemented) | `X-Content-Type-Options`, `X-Frame-Options`, `Referrer-Policy`, `Cache-Control: no-store` on API responses. Explicit CORS allow-list (empty by default). Request IDs. Request paths are logged without query strings. |
| Supply chain | Dependabot for Cargo, npm, Actions and Docker. Scheduled `cargo audit`. |

### Rotating the encryption key

1. Generate a new key (`openssl rand -base64 32`).
2. Move the current key to `AH_ENCRYPTION_PREVIOUS_KEYS` as `<old id>:<old key>`.
3. Set the new key in `AH_ENCRYPTION_KEY` with a new `AH_ENCRYPTION_KEY_ID` (for example `k2`).
4. Restart the API. New values use the new key; old values stay readable with the previous one.
   A re-encryption job (planned) will let the old key be removed afterwards.

## 12. API design

* REST with JSON under `/api/v1` (business endpoints) plus `/health/live` and `/health/ready`.
* OpenAPI 3.1 generated by Utoipa at `/api-docs/openapi.json`. The document is the contract for
  the frontend, and CI checks that it builds.
* Errors use RFC 9457 `application/problem+json`. Each error class has a stable `type` URN
  (`urn:achievementhub:problem:<slug>`, for example `not-found`), so clients branch on `type`
  rather than on messages. Error details never echo user input.
* Cursor pagination for large lists (games, achievements, history) _(M2)_.
* Optional provider data is returned as `Field<T>` objects (see §6.3).
* Authentication _(M2d)_: `Authorization: Bearer <session token>` on every endpoint that needs a
  user; 401 `unauthenticated` (with `WWW-Authenticate: Bearer`) without a valid session, 403
  `forbidden` for administrator endpoints called by members. The OpenAPI document declares the
  `session` security scheme on those endpoints.

## 13. Frontend architecture

* Next.js App Router with React Server Components. Data fetching happens on the server through a
  BFF layer (`web/src/lib/api`) that reads `API_INTERNAL_URL` at runtime.
* Authentication _(M2d)_: Server Actions call the API's sign-in and registration endpoints and
  store the returned token in the `ah_session` cookie (`HttpOnly`, `SameSite=Lax`, `Secure`
  unless `AH_COOKIE_SECURE=false`), which expires with the session's absolute lifetime. Pages live
  in two route groups: `(auth)` (sign-in, registration) and `(app)` (everything else, inside the
  application frame). `proxy.ts` redirects on the cookie's presence only; the API validates the
  session, and a rejected one ends at `/auth/expired`, which clears the cookie. The signed-in user
  streams into the sidebar behind a `<Suspense>` boundary, so the rest of the page prerenders.
* UI kit: shadcn/ui (Radix primitives) styled with Tailwind CSS v4 design tokens. Charts use
  Recharts _(M5)_.
* The visual direction is "Retro Arcade 90s" (see [`DESIGN.md`](DESIGN.md)): dark-first, neon
  accents used sparingly, Press Start 2P for small headings, Space Grotesk for UI text, IBM Plex
  Mono for statistics. CRT scanlines can be turned off, and reduced motion is respected.
* Each provider has an identity colour and a label. Official logos are not shipped, to avoid
  trademark issues. Metrics are shown only when the provider's capabilities include them.

## 14. Observability

* `tracing` with an `EnvFilter`, and pretty or JSON output (`AH_LOG_FORMAT`).
* Every request gets an `x-request-id`, which is propagated in the response and recorded in the
  request span.
* `/health/live` tells the orchestrator the process is alive. `/health/ready` checks dependencies,
  with a timeout per probe, and returns `503` when one is down.
* _(M3)_ Sync metrics: runs, durations and API calls per provider, exposed in the UI.

## 15. Deployment

* `docker-compose.yml` runs `postgres`, `api` and `web` with health checks and a named volume.
* The API applies embedded migrations at startup (`AH_DATABASE_RUN_MIGRATIONS=true` by default).
* All configuration comes from environment variables (see `.env.example`).
* Images are multi-stage and run as a non-root user. They target a home server or NAS
  (`linux/amd64` first, `linux/arm64` in M8).

## 16. Testing strategy

| Level | Scope | Runs without network |
|-------|-------|----------------------|
| Unit | Domain rules, config parsing, services with fake ports | Yes |
| HTTP | Axum router through `tower::ServiceExt::oneshot` with fake probes | Yes |
| Integration | Repositories and migrations against PostgreSQL (`#[ignore]`d locally, run in CI) | Needs PostgreSQL |
| Contract _(M2)_ | A shared suite every adapter must pass (invariants, error classification) | Yes, with fixtures |
| Provider _(M3+)_ | Adapter against fictitious fixtures served by a local fake of the provider (Axum), plus contract checks | Yes |
| Sync _(M3)_ | Engine with a scripted provider: retries, backoff, isolation, dedupe | Yes |
| Mapping _(M6)_ | Mapping validation, precedence, version upgrades | Yes |
| Security _(M2+)_ | Session handling, CSRF, authorization, secret redaction, rate limits | Yes |
| Frontend | Vitest and Testing Library for components and lib code. Type check, lint and build in CI. | Yes |

Scripted providers used in tests live in test code only and are never registered in a production
registry.

## 17. Decision log

| ID | Decision | Rationale |
|----|----------|-----------|
| D1 | Hexagonal layering in a Cargo workspace | Enforces "domain independent from external APIs" at compile time |
| D2 | `Field<T>` with four states | Requirement to separate unavailable, unsupported and not-synced data |
| D3 | Provider-namespaced `ScoreKind`, no global score | Requirement not to compare heterogeneous metrics |
| D4 | PostgreSQL job queue (`SKIP LOCKED`) | One stateful dependency, simple self-hosting, transactional enqueue |
| D5 | Single binary with API, scheduler and workers | Simple NAS deployment, with roles still separable later |
| D6 | BFF: browser → Next.js → API | Same-origin cookies, no credentials in the browser, API not public |
| D7 | Descriptors for unavailable providers, no fake adapters | Honest UI ("why can't I connect PlayStation?") without pretending |
| D8 | Mappings reference provider achievement IDs and are versioned | Stable across renames and translations, shareable and reviewable |
| D9 | Adopt new dependency majors only through Dependabot PRs that pass CI | Milestone 1 started on axum 0.8, sqlx 0.8, utoipa 5 and tower-http 0.6. tower-http 0.7 has since been adopted (CI green, MSRV included). sqlx 0.9 and utoipa 6 wait for an MSRV decision, because utoipa 6 needs Rust 1.88. |
| D10 | The API accepts sessions only as bearer tokens; the web server holds them in an HttpOnly cookie | No cookie-based CSRF surface on the API, one authentication scheme for every client, and tokens never reach browser scripts |
| D11 | Authentication rate limits live in the API process, in memory | No extra service for a single-instance, self-hosted deployment. Limits reset on restart and are per process; a shared store (PostgreSQL or Redis) becomes necessary if the API is ever scaled out |
| D12 | Synchronization runs in the API process: one worker, a scheduler, a PostgreSQL queue | One container to deploy; the queue and leases already allow more workers or a separate worker process later. Provider limits are in memory, so they reset on restart, which a daily cap of 100,000 tolerates |
| D13 | Bundled collection mappings are JSON files compiled into the binary | A release carries the mappings it was tested with, no YAML parser is added, and a broken mapping fails the tests instead of a user start-up. User mappings (M6) will live in the database |
