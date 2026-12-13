# Roadmap

Development proceeds milestone by milestone. Each milestone ends with tests, a CI run and updated
documentation. A milestone is "done" only when its exit criteria are verified.

## Milestone 1: Foundation _(done)_

Deliverables:

- [x] Requirements analysis and target architecture ([`ARCHITECTURE.md`](ARCHITECTURE.md))
- [x] Provider contract and feasibility analysis ([`PROVIDER_INTEGRATION.md`](PROVIDER_INTEGRATION.md))
- [x] Rust workspace with `domain`, `application`, `infrastructure` and `api` crates
- [x] Foundational domain primitives: `Field<T>`, `ProviderId`, `ScoreKind`/`Score`/`ScoreTotals`
- [x] PostgreSQL connection with startup retry and an embedded migrator
- [x] Health endpoints (`/health/live`, `/health/ready`) and an OpenAPI document
- [x] Next.js app shell with the arcade design system, navigation and honest empty states
- [x] Docker images, Docker Compose, GitHub Actions CI
- [x] Open-source repository files (README, license, contributing, security, templates)

Exit criteria:

- [x] CI green on GitHub: `cargo fmt`, `clippy -D warnings`, Rust tests including PostgreSQL
      integration, web lint, type check, tests and build, Docker image builds
- [x] `docker compose up` serves the web UI, which reports the API and database as online

## Milestone 2: Provider architecture _(done)_

Delivered as four pull requests:

- [x] **2a. Provider SDK and registry**
  - [x] `ah-provider-sdk`: `GamingProvider`, `ProviderDescriptor`, capabilities, provider DTOs, `ProviderError`
  - [x] Contract checks for descriptors and adapter responses
  - [x] Provider registry, including descriptors for unavailable providers
  - [x] `GET /api/v1/providers`, RFC 9457 error responses, web UI reading the catalog from the API
- [x] **2b. Domain model and persistence**
  - [x] Unified domain model: users, gaming accounts, games, achievements, unlocks, progress, sync runs
  - [x] First schema migration (users, accounts, games, achievements, unlocks, progress, sync)
  - [x] Repository ports and PostgreSQL repositories; snapshots stored atomically after contract checks
  - [x] Integration tests against PostgreSQL on a dedicated test database
- [x] **2c. Provider configuration and secrets**
  - [x] Instance settings declared by providers, read from the environment
  - [x] Operator overrides in the database (enabled, sync interval, stricter rate limits)
  - [x] Credential encryption (AES-256-GCM) with key rotation, and an encrypted credential vault
  - [x] Provider setup reported by the API and shown on Connected Accounts
- [x] **2d. Accounts and security**
  - [x] AchievementHub accounts: Argon2id passwords, the first user administers the instance,
        registration closed afterwards unless the operator opens it
  - [x] Sessions: opaque random tokens stored as hashes, idle and absolute expiry, sign-out
  - [x] Web sign-in and registration; the token stays in an HttpOnly cookie on the web server
  - [x] CSRF protection (bearer-only API, Server Actions with origin checks, SameSite cookie)
  - [x] Request validation with field errors, rate limiting of sign-in and registration
  - [x] Audit log of security events, readable by the administrator
  - [x] Linked gaming accounts per user (list, unlink) and provider configuration for the
        administrator

## Milestone 3: Steam integration _(done)_

Delivered as four pull requests:

- [x] **3a. Steam adapter**
  - [x] `ah-provider-steam`: Steam Web API client for profile, library, achievement schema,
        unlocks and global rarity, with classified errors
  - [x] Steam OpenID 2.0 protocol: sign-in redirect and strict assertion verification
        (`check_authentication`)
  - [x] Tests against fictitious fixtures served by a local fake Steam; contract checks; an
        optional live smoke test with the developer's own key
  - [x] Shared outbound HTTP client (HTTPS only, timeouts, identifying user agent)
- [x] **3b. Account linking**
  - [x] Linking service: single-use link requests bound to the user, stored as hashes and valid
        for 10 minutes; linking again refreshes the account; credentials (if any) go to the vault
  - [x] `POST /api/v1/me/accounts/link/{provider}` and `.../complete`; providers report whether
        they are linkable on this instance (`AH_PUBLIC_URL` and provider settings)
  - [x] Web: "Link Steam" on Connected Accounts, the callback route, linked accounts with unlink
  - [x] Audit events for linked accounts and refused links
- [x] **3c. Sync engine**
  - [x] PostgreSQL queue (`sync_jobs`): one job per account, claimed with `FOR UPDATE SKIP LOCKED`,
        with a lease so a dead worker's job is picked up again
  - [x] Engine: full sync first and then weekly, incremental (new or recently played games) in
        between; each game stored in its own transaction; partial runs; interrupted runs closed
  - [x] Per-provider request budget (rate and daily cap, enforced per HTTP request), circuit
        breaker, retries with exponential backoff and full jitter honouring `Retry-After`
  - [x] Scheduler (provider interval, default 6 hours), "Sync now", status and history in the API
        and on Connected Accounts
- [x] **3d. Steam data in the UI**
  - [x] `GET /api/v1/me/summary`, `GET /api/v1/me/games` (sorting) and one game with its
        achievements, every optional value as a `Field`
  - [x] Overview totals and latest unlocks, My Games, and a page per game with its achievements
        (unlocked with their time, hidden ones without an invented description, global rarity)
  - [x] Steam is Available: verified end to end against the live Steam Web API

## Milestone 4: RetroAchievements integration

Delivered as four pull requests, like Milestone 3:

- [x] **4a. RetroAchievements adapter**
  - [x] `ah-provider-retroachievements`: Web API client for profile, library (paginated), last
        play times, achievements with softcore and hardcore unlocks, rarity and the unlocks between
        two dates, with classified errors
  - [x] Users addressed by ULID; linking by username as a public profile in the adapter
  - [x] Tests against fictitious fixtures served by a local fake API; contract checks; an optional
        live smoke test with the developer's own key
- [ ] **4b. Account linking**: form-based linking (username) in the linking service, the API and
      Connected Accounts, labelled as a public profile; optional own web API key, stored encrypted
- [ ] **4c. Sync**: hardcore unlocks stored and counted separately, playtime per game, completion
      awards (beaten, completed, mastered), incremental sync from the unlock feed
- [ ] **4d. Interface**: hardcore and softcore completion, points, softcore points and
      RetroPoints kept apart, award badges; RetroAchievements **Available**

## Milestone 5: Multi-platform dashboard

- Overview, Game Explorer, Achievement Explorer, Statistics (Recharts), provider management
- Achievement medal cards and unlock notifications
- Cross-platform game linking (identifier-based, suggestions, manual)

## Milestone 6: Collection mapping

- [x] Mapping file format (JSON, `achievementhub.collection-mapping/v1`) and validation, delivered
  ahead of Milestone 4
- [x] Kingdom Hearts HD 1.5+2.5 ReMIX and 2.8, Spyro Reignited Trilogy and Crash Bandicoot N. Sane
  Trilogy mappings, built from the real Steam achievement schema (Kingdom Hearts and Spyro are
  drafts to review)
- [x] Collections split into their games on the game page (My Games lists the collection as one
  game)
- [ ] Halo: The Master Chief Collection (its API names are numbered pages, not games)
- [ ] User mappings, overrides, import and export, versioning of applied mappings

## Milestone 7: Additional providers

- PlayStation Network: re-evaluate legitimate options; integrate only if technically and legally possible
- Xbox Network: confirm eligibility of the documented sign-in flow; integrate only if permitted
- GOG and Epic Games: analysis

## Milestone 8: Release

- Full test pass, security review, documentation review
- Production Docker images (multi-arch), release workflow, `v1.0.0` on GitHub
