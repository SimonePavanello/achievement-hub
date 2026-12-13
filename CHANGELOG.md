# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Milestone 4c (synchronizing RetroAchievements):
  - Playtime per game, and the last play time of recently played games, kept for older ones.
  - Completion awards (beaten in softcore or hardcore mode, completed, mastered): the highest one
    per game, stored and reported by the API with the hardcore unlock count.
  - Incremental runs also follow achievement counts, awards and RetroAchievements' unlock feed,
    so a new unlock or an achievement earned again in hardcore mode is picked up without a full
    run.
  - Provider SDK: `completion_award` on library entries, `playtime_minutes` on game snapshots, and
    `check_game_summary`.
- Milestone 4b (linking RetroAchievements accounts):
  - Connected Accounts links a RetroAchievements profile with a form: the username, and
    optionally the user's own web API key, which is checked and then stored encrypted. The key
    input appears only when the instance has `AH_ENCRYPTION_KEY`.
  - Such accounts are labelled as public profiles: AchievementHub reads public data and does not
    prove that the profile belongs to the user.
  - `POST /api/v1/me/accounts/link/{provider}/form`, and `link_method` and `link_form` in the
    provider setup. Clear errors for an unknown username and a rejected key; values are never
    echoed.
  - Provider SDK: descriptors declare the inputs of their link form, checked by the contract.
- Milestone 4a (RetroAchievements adapter):
  - `ah-provider-retroachievements`, built only on the official RetroAchievements Web API:
    profile with points, softcore points and RetroPoints; the whole library across pages, with the
    last play time of recently played games; achievements with softcore and hardcore unlocks,
    rarity and categories; unlocks between two dates for incremental sync.
  - Users are addressed by their ULID, which never changes; linking by username as a public
    profile is ready in the adapter and arrives in the interface with 4b.
  - Errors classified without URLs or keys: invalid instance key, invalid own key, unknown users
    and games, rate limiting with `Retry-After`, unavailability.
  - RetroAchievements moves from Planned to **In development**.
- Collection mappings (part of Milestone 6, delivered before Milestone 4):
  - A provider game that bundles several games is split into them on its page: the games of the
    collection with their own achievements and completion, and the achievements grouped by game.
    My Games keeps the collection as one entry and says how many games it contains.
  - Mapping files in `mappings/<provider>/<game>.json` (`achievementhub.collection-mapping/v1`),
    compiled into the API and validated at start-up. Achievements that no game claims stay
    visible as the collection's "other achievements".
  - Steam mappings for Crash Bandicoot N. Sane Trilogy, Spyro Reignited Trilogy, Kingdom Hearts HD
    1.5+2.5 ReMIX and Kingdom Hearts HD 2.8 Final Chapter Prologue. The Spyro and Kingdom Hearts
    splits are drafts inferred from the Steam achievement schema, and the interface says so.
  - The game list of the API marks collections (`collection`); the game detail reports the games
    of the collection and each achievement's game (`part`).
- Milestone 3d (Steam data in the UI):
  - Overview: totals over synchronized games (games, achievements, unlocked, completion, perfect
    games, playtime) and the latest unlocks.
  - My Games: every game of the linked accounts, sortable by recent play, title, completion and
    playtime, with completion bars.
  - A page per game with its achievements: unlocked ones with their time, hidden ones flagged
    (Steam withholds their description, and none is invented), global rarity, removed ones kept.
  - `GET /api/v1/me/summary`, `GET /api/v1/me/games`,
    `GET /api/v1/me/accounts/{account_id}/games/{game_id}`.
  - Steam is now **Available**.
- Milestone 3c (sync engine):
  - Background synchronization of linked accounts: a PostgreSQL queue (`sync_jobs`, one job per
    account, `FOR UPDATE SKIP LOCKED`, leases), one worker and a scheduler in the API process
    (`AH_SYNC_ENABLED`). The first run is full, then incremental runs fetch only new or
    recently played games, with a full run at least weekly.
  - Per-provider request budget enforced on every HTTP request (Steam: 1 per second, 100,000 per
    day), circuit breaker, retries with exponential backoff and full jitter honouring
    `Retry-After`; private profiles and revoked access mark the account as needing attention.
  - "Sync now" (`POST /api/v1/me/accounts/{id}/sync`), run history
    (`GET /api/v1/me/accounts/{id}/sync-runs`) and each account's sync state on Connected Accounts,
    refreshed automatically while a job runs.
  - `AH_DEFAULT_LOCALE`: the language requested from providers for names and descriptions.
- Milestone 3b (account linking):
  - "Link Steam" on Connected Accounts: sign in on Steam, come back linked. Linking again
    refreshes the account's name and avatar.
  - Link requests are single use, bound to the user who started them, valid for 10 minutes and
    stored as hashes (`link_attempts` table); starting a link is limited to 20 per hour per user.
  - `POST /api/v1/me/accounts/link/{provider}` and `POST /api/v1/me/accounts/link/{provider}/complete`.
    Providers report `linkable` in their setup; `AH_PUBLIC_URL` (default `http://localhost:3000`
    in Docker) is listed when it is missing.
  - The user's linked accounts on Connected Accounts, with an unlink confirmation.
  - Audit events `gaming_account.linked` and `gaming_account.link_failed`.
- Milestone 3a (Steam adapter):
  - `ah-provider-steam` crate: profile, library (playtime, last played, icons), achievement
    schema, unlocks with times, hidden achievements and global rarity from the official Steam Web
    API, in the account's language. Unknown values stay `Unavailable` (for example an unlock time
    of `0`); games without stats have no achievements and cost a single call.
  - Classified errors: private game details, invalid instance key, rate limiting with
    `Retry-After`, unavailability and unexpected responses. Messages never include URLs or keys.
  - Steam OpenID 2.0: sign-in redirect and assertion verification (return URL, state, claimed ID,
    signed fields, `check_authentication`).
  - Shared outbound HTTP client: rustls, HTTPS only, no redirects, timeouts, identifying user agent.
  - Steam is now **In development** in the provider catalog.
- Milestone 2d (accounts and security):
  - AchievementHub accounts with Argon2id password hashing (12 to 128 characters, no composition
    rules). The first account administers the instance; registration then closes unless
    `AH_REGISTRATION_OPEN=true`.
  - Sessions as opaque 256-bit tokens stored as SHA-256 hashes, with idle (`AH_SESSION_IDLE_DAYS`)
    and absolute (`AH_SESSION_LIFETIME_DAYS`) expiry. Sign-in answers the same way, in the same
    time, for unknown emails.
  - `/api/v1/auth/{status,register,login,logout}`, `/api/v1/me`, `/api/v1/me/accounts` (list,
    unlink), `/api/v1/admin/providers/{id}/config` and `/api/v1/admin/audit-log`.
  - Request validation with per-field errors (`validation-failed`, 422), malformed bodies (400),
    a 64 KiB body limit, and `Cache-Control: no-store` on every API response.
  - Rate limiting of sign-in (per client and per account) and registration, answered with 429 and
    `Retry-After`. Client IPs come from `X-Forwarded-For` only with `AH_TRUST_FORWARDED_FOR`.
  - Audit log of registrations, sign-ins (including failed and throttled ones), sign-outs,
    provider configuration changes and unlinked accounts.
  - Web sign-in and registration pages, an HttpOnly `ah_session` cookie (`AH_COOKIE_SECURE`),
    redirects for signed-out visitors, and the signed-in user with a sign-out button in the
    sidebar.
- Milestone 2c (provider configuration and secrets):
  - Providers declare instance settings such as `STEAM_WEB_API_KEY`; only declared environment
    variables are read.
  - Provider setup per instance (enabled, configured, missing settings by name), reported by
    `GET /api/v1/providers` and shown on Connected Accounts.
  - Operator overrides in the new `provider_configurations` table, validated (sync interval of at
    least 15 minutes, never above a provider's published daily cap).
  - AES-256-GCM encryption of gaming-account credentials (`AH_ENCRYPTION_KEY`), bound to each
    account, with key rotation (`AH_ENCRYPTION_KEY_ID`, `AH_ENCRYPTION_PREVIOUS_KEYS`).
- Milestone 2b (domain model and persistence):
  - Domain entities: `User`, `GamingAccount`, `Game`, `ProviderGame`, `Achievement`, `Unlock`,
    `GameProgress` (completion per variant) and `SyncRun` (validated state transitions), with
    UUIDv7 IDs and provider-assigned external IDs.
  - First database migration: users, gaming accounts, games, provider games, achievements,
    unlocks, game progress and sync runs, with named constraints and one running sync per account.
  - Repository ports and PostgreSQL repositories. A game snapshot is checked against the provider
    contract and stored in one transaction; removed achievements are kept as history.
  - `ProgressQueries` reads the library and achievements with explicit `Field` states.
  - Rust integration tests run on a separate test database that `scripts/check.*` recreates.
- Milestone 2a (provider architecture):
  - `ah-provider-sdk` crate: `GamingProvider` trait, `ProviderDescriptor`, capabilities, metrics,
    rate-limit policy, provider DTOs, classified `ProviderError`, and contract checks for
    descriptors and adapter responses.
  - Domain types: `TrophyGrade`, `AchievementCategory`, `UnlockVariant`, `Percentage`.
  - `ProviderRegistry` with the built-in catalog of nine providers (Steam and RetroAchievements
    planned; PlayStation, Xbox, GOG, Epic Games, Ubisoft Connect, EA app and Nintendo
    unavailable, each with its reason).
  - `GET /api/v1/providers` and `GET /api/v1/providers/{id}`.
  - RFC 9457 problem responses, including for unknown routes.
  - The Overview and Connected Accounts pages load the catalog from the API.
- Milestone 1 (Foundation):
  - Architecture (`docs/ARCHITECTURE.md`), provider integration and feasibility analysis
    (`docs/PROVIDER_INTEGRATION.md`), roadmap and design system documentation.
  - Rust workspace with `ah-domain`, `ah-application`, `ah-infrastructure` and `ah-api` crates.
  - Domain primitives: `Field<T>` (available / unavailable / unsupported / not synced),
    `ProviderId`, and non-comparable `ScoreKind` / `Score` / `ScoreTotals`.
  - Environment-based configuration with validation and secret redaction.
  - PostgreSQL pool with startup retry, an embedded SQLx migrator and a readiness probe.
  - HTTP API: `/health/live`, `/health/ready`, `/api-docs/openapi.json`, request IDs, request
    tracing, security headers, CORS allow-list, graceful shutdown.
  - Next.js web app with the "Insert Coin" arcade design system, sidebar navigation, Overview,
    My Games, Achievements, Collections, Statistics, Connected Accounts and Settings pages,
    a live system status card, theme, CRT and reduced-motion preferences.
  - Docker images for the API and the web UI, Docker Compose stack with PostgreSQL.
  - Docker development toolbox (`dev` profile with `rust` and `node` services) and
    `scripts/check.ps1` / `scripts/check.sh`, so every CI check runs with only Docker installed.
  - GitHub Actions: CI (Rust, MSRV, web, Docker smoke test), weekly security audit, Dependabot.
  - Open-source project files: license, contributing guide, code of conduct, security policy,
    issue and pull request templates.

### Changed

- Provider SDK: `AccountContext` carries a `RequestBudget` that adapters acquire before every
  request, and is built with `AccountContext::new` and `with_*` methods.
- `LinkResponse::Callback` (provider SDK) carries the `LinkRequest` it answers, so adapters can
  check the return URL and state.
- Node.js 26 everywhere: web Docker image, CI, the dev toolbox and `engines` (`@types/node` 26).
- tower-http 0.7, Tailwind CSS 4.3.5, `actions/checkout` and `actions/setup-node` v7.
- Dependabot ignores `dtolnay/rust-toolchain` (its ref is the MSRV, not an action release) and
  TypeScript 7 until typescript-eslint supports it.
- TypeScript 6.
- `SecretCipher` (port) reports whether a key is configured.

### Fixed

- RetroAchievements achievement categories (progression, win condition, missable) are read: the
  live API sends `Type`, not the documented `type`.
- A game with playtime but no last play time is no longer shown as "never played".
- My Games and the game page say "never played" only when the provider reports it, not when it
  does not report play times at all.
- Global rarity is rounded to one decimal (`76.8%`, `<0.1%`).
- Latest unlocks list an achievement unlocked in hardcore mode once, not twice.
- The overview leaves out the playtime total when no game reports playtime.

### Security

- Updated serde to 1.0.230 (1.0.229 was yanked).
- `.cargo/audit.toml` documents two advisories (RUSTSEC-2023-0071 `rsa`, RUSTSEC-2026-0459
  `libsqlite3-sys`). They affect sqlx's MySQL and SQLite drivers, which are listed in `Cargo.lock`
  but never compiled. To be revisited with sqlx 0.9.

[Unreleased]: https://github.com/SimonePavanello/achievement-hub/commits/main
