# AchievementHub

[![CI](https://github.com/SimonePavanello/achievement-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/SimonePavanello/achievement-hub/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Insert Coin. Track Your Legacy.**

AchievementHub is an open-source, self-hostable hub for your video game achievements and trophies.
It brings your progress from several gaming platforms into one profile and one dashboard,
without tying the core to any single provider.

> **Project status: Milestone 4 (RetroAchievements), in progress.** Steam is connected: link
> an account, synchronize it and browse your games and achievements. Collections such as Kingdom
> Hearts HD 1.5+2.5 ReMIX are split into their games. RetroAchievements profiles can be linked
> by username and synchronized, with playtime and awards, as a preview; its interface comes next.
> See the [roadmap](#roadmap).

---

## Table of contents

- [Vision](#vision)
- [Features](#features)
- [Supported providers](#supported-providers)
- [Architecture](#architecture)
- [Technology stack](#technology-stack)
- [Installation](#installation)
- [Configuration](#configuration)
- [API documentation](#api-documentation)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

## Vision

Most players have achievements scattered across Steam, PlayStation, Xbox, RetroAchievements and
more. AchievementHub is meant to be the **personal gaming achievement hub** that aggregates them:

* one profile, many gaming accounts;
* global statistics, plus per-provider statistics that respect each platform's own metrics;
* games recognized across platforms while their achievements stay separate;
* bundles such as *Kingdom Hearts HD 1.5+2.5 ReMIX* split into the games they really contain;
* runs on your own server or NAS with a single `docker compose up`.

Three rules guide the design:

1. **The data model is universal.** Nothing is shaped after one provider's API.
2. **Metrics are never mixed.** Xbox Gamerscore, RetroAchievements points and PlayStation trophies
   are not added into a single score.
3. **Providers are independent.** A problem with one integration never breaks the others.

## Features

| Feature | Status |
|---------|--------|
| Provider-agnostic domain model with explicit "unavailable / unsupported / not synced" data states | Foundations in place (M1). Full model in M2. |
| Provider adapter architecture with capability discovery, health and rate limiting | SDK, registry and catalog API in place (M2a). Health and rate limiting arrive with the sync engine (M3). |
| Steam and RetroAchievements integrations | M3, M4 |
| Per-provider, independent synchronization (manual, scheduled, incremental, retries with backoff) | In place for Steam (M3) |
| Multi-platform dashboard, Game Explorer, Achievement Explorer, Statistics | Overview totals, My Games and game pages with synchronized data (M3). Explorers and statistics in M5. |
| Cross-platform game linking | M5 |
| Collection achievement mapping (versioned JSON files, shareable) | Bundled mappings in place: the Kingdom Hearts, Spyro and Crash collections show their games on the game page. User mappings in M6. |
| AchievementHub accounts, secure sessions, encrypted credentials, audit log | In place (M2) |
| Arcade-inspired UI with dark mode, optional CRT effect, reduced motion | In place (M1) |
| Self-hosting with Docker Compose | In place (M1) |

## Supported providers

A provider is listed as **Available** only once its integration really works.

| Provider | Status | Notes |
|----------|--------|-------|
| Steam | **Available** | Official Steam Web API with your own key. Link by signing in on Steam (OpenID); library, achievements, unlock times, hidden achievements and global rarity, synchronized in the background. |
| RetroAchievements | In development (M4) | Official Web API, including hardcore unlocks, playtime and completion awards. Link a public profile by username (optionally with your own web API key, stored encrypted); the interface for hardcore and awards follows. |
| PlayStation Network | Unavailable | Sony offers no public trophy API. Community tools need a browser session token, which AchievementHub will not collect. Re-evaluated in M7. |
| Xbox Network | Unavailable | Microsoft documents sign-in for Xbox *title* websites. Eligibility of third-party apps is unconfirmed. Feasibility review in M7. |
| GOG, Epic Games, Ubisoft Connect, EA app, Nintendo | Unavailable | No public API for player achievements. |

Status values: **Available**, **In development**, **Planned**, **Unavailable**. The research
behind each status and every API limitation is documented in
[`docs/PROVIDER_INTEGRATION.md`](docs/PROVIDER_INTEGRATION.md).

## Architecture

```mermaid
flowchart LR
    browser([Browser]) --> web[Web UI<br/>Next.js]
    web -->|server-side| api[API<br/>Rust · Axum]
    api --> db[(PostgreSQL)]
    api --> steam[Steam adapter]
    api --> ra[RetroAchievements adapter]
```

* **Hexagonal Rust workspace**: `ah-domain` (pure model) ← `ah-application` (use cases and ports)
  ← `ah-infrastructure` (PostgreSQL, configuration, telemetry) ← `ah-api` (HTTP and composition
  root). Provider adapters will depend only on a small provider SDK crate.
* **Backend-for-frontend**: the browser only talks to the web server, which calls the API
  internally. Provider credentials never reach the browser.
* **PostgreSQL** is the only stateful dependency, including the future sync job queue.

Read the full design in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and the visual identity in
[`docs/DESIGN.md`](docs/DESIGN.md).

## Technology stack

| Layer | Technologies |
|-------|--------------|
| Backend | Rust (stable, MSRV 1.85), Tokio, Axum, SQLx, Serde, Tracing, Utoipa (OpenAPI), async-trait. Validator and Reqwest arrive with M2 and M3. |
| Database | PostgreSQL 17 |
| Frontend | Next.js 16 (App Router), React 19, TypeScript, Tailwind CSS 4, shadcn/ui (Radix). Recharts arrives with the statistics in M5. |
| Infrastructure | Docker, Docker Compose, GitHub Actions, Dependabot |

## Installation

### Docker Compose (recommended)

Requirements: Docker with the Compose plugin.

```sh
git clone https://github.com/SimonePavanello/achievement-hub.git
cd achievement-hub
cp .env.example .env
# Edit .env and set POSTGRES_PASSWORD to a long random value (letters, digits, - and _ only).
docker compose up -d --build
```

Then open <http://localhost:3000> and create the first account: it becomes the administrator of
the instance. Registration then closes, unless you set `AH_REGISTRATION_OPEN=true`. The Overview
page shows whether the API and the database are online.

| Service | Port | Exposure |
|---------|------|----------|
| Web UI | `3000` (`WEB_PORT`) | All interfaces. Put it behind a reverse proxy with TLS for remote access. |
| API | `8080` (`API_PORT`) | Bound to `127.0.0.1`. The web UI reaches it on the internal network. |
| PostgreSQL | `5432` (`POSTGRES_PORT`) | Bound to `127.0.0.1` |

Data is stored in the `postgres-data` Docker volume.

### Development

Docker is all you need: the Rust and Node toolchains run in containers (the `dev` profile of
`docker-compose.yml`).

```sh
./scripts/check.sh        # Linux/macOS: every CI check
.\scripts\check.ps1       # Windows PowerShell: every CI check
```

Native toolchains (Rust 1.85+, Node.js 26+) work too. See
[CONTRIBUTING.md](CONTRIBUTING.md#development-setup).

## Configuration

All configuration comes from environment variables. [`.env.example`](.env.example) lists every
variable with comments.

| Variable | Default | Purpose |
|----------|---------|---------|
| `DATABASE_URL` | required | PostgreSQL connection URL for the API |
| `AH_BIND_ADDRESS` | `0.0.0.0:8080` | API listen address |
| `AH_CORS_ALLOWED_ORIGINS` | empty | Browser origins allowed to call the API directly |
| `AH_DATABASE_MAX_CONNECTIONS` | `10` | Pool size |
| `AH_DATABASE_ACQUIRE_TIMEOUT_SECS` | `5` | Pool acquire timeout |
| `AH_DATABASE_CONNECT_ATTEMPTS` | `10` | Startup connection attempts, with backoff |
| `AH_DATABASE_RUN_MIGRATIONS` | `true` | Apply migrations at startup |
| `AH_LOG` / `RUST_LOG` | `info,sqlx=warn` | Log filter |
| `AH_LOG_FORMAT` | `pretty` (`json` in Docker) | Log format |
| `API_INTERNAL_URL` | `http://localhost:8080` | How the web server reaches the API |
| `AH_ENCRYPTION_KEY` | empty | Key for stored credentials: 32 random bytes in base64 (`openssl rand -base64 32`). Back it up. |
| `AH_ENCRYPTION_KEY_ID` | `k1` | ID stored with each ciphertext. Change it when you change the key. |
| `AH_ENCRYPTION_PREVIOUS_KEYS` | empty | Previous keys (`id:base64,…`) that only decrypt, for key rotation |
| `AH_REGISTRATION_OPEN` | `false` | Allow registration after the first (administrator) account |
| `AH_SESSION_IDLE_DAYS` | `7` | A session ends after this many days without activity |
| `AH_SESSION_LIFETIME_DAYS` | `30` | A session ends after this many days in any case |
| `AH_TRUST_FORWARDED_FOR` | `false` (`true` in Docker) | Take the client IP from `X-Forwarded-For`. Only when the API is reached through the web container. |
| `AH_SYNC_ENABLED` | `true` | Synchronize linked accounts in the background (every 6 hours by default, configurable per provider) |
| `AH_DEFAULT_LOCALE` | `en` | Language requested from providers for game and achievement names, for example `it` |
| `AH_PUBLIC_URL` | empty (`http://localhost:3000` in Docker) | Where browsers reach the web UI. Steam sends users back there after they sign in to link an account. |
| `AH_COOKIE_SECURE` | `true` | Web: send the session cookie over HTTPS only (browsers accept it on `localhost`). `false` only for plain HTTP on a trusted network. |
| `STEAM_WEB_API_KEY` | empty | Steam Web API key of this instance (from Milestone 3) |
| `RA_WEB_API_KEY` | empty | RetroAchievements web API key of this instance (from Milestone 4) |

The Connected Accounts page shows which provider settings are missing on your instance. Key
rotation is described in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md#rotating-the-encryption-key).

## API documentation

The API publishes an OpenAPI 3.1 document generated from the code:

* `GET /api-docs/openapi.json`: OpenAPI document (open it in any OpenAPI viewer)
* `GET /health/live`: liveness (the process is running)
* `GET /health/ready`: readiness (dependencies reachable). Returns `503` otherwise.
* `GET /api/v1/providers`: every known provider with its integration status, capabilities and
  metrics, including unavailable providers and the reason.
* `GET /api/v1/providers/{id}`: one provider.
* `/api/v1/auth/{status,register,login,logout}`: AchievementHub accounts and sessions. Sessions
  are bearer tokens (`Authorization: Bearer <token>`).
* `GET /api/v1/me/summary`, `GET /api/v1/me/games` and
  `GET /api/v1/me/accounts/{account_id}/games/{game_id}`: totals, the library and one game with its
  achievements, from synchronized data.
* `POST /api/v1/me/accounts/{id}/sync` and `GET /api/v1/me/accounts/{id}/sync-runs`: synchronize an
  account now, and its synchronization history.
* `POST /api/v1/me/accounts/link/{provider}` and `POST /api/v1/me/accounts/link/{provider}/complete`:
  link a gaming account through the provider's own sign-in page.
* `POST /api/v1/me/accounts/link/{provider}/form`: link a gaming account with the provider's link
  form (for example a public RetroAchievements username).
* `GET /api/v1/me`, `GET /api/v1/me/accounts`, `DELETE /api/v1/me/accounts/{id}`: the signed-in
  user and their linked gaming accounts.
* `/api/v1/admin/providers/{id}/config` (`GET`, `PUT`) and `GET /api/v1/admin/audit-log`:
  administration, for the administrator only.

Business endpoints are versioned under `/api/v1`. Errors are RFC 9457 problem details
(`application/problem+json`) with a stable `type` URN.

## Roadmap

| Milestone | Scope | Status |
|-----------|-------|--------|
| 1. Foundation | Repository, Rust architecture, PostgreSQL, Next.js, Docker Compose, CI, architecture docs | Done |
| 2. Provider architecture | Provider SDK and registry, capabilities, unified domain model, configuration, accounts and security | Done |
| 3. Steam | API client, OpenID, library, achievements, sync engine | Done |
| 4. RetroAchievements | API client, linking, achievements, hardcore, sync | In progress: adapter, linking and sync done |
| 5. Multi-platform dashboard | Overview, explorers, statistics, provider management, cross-platform linking | Planned |
| 6. Collection mapping | Collections, mapping files, the Kingdom Hearts example, custom mappings | In progress: bundled mappings done |
| 7. Additional providers | PlayStation and Xbox feasibility, GOG and Epic analysis | Planned |
| 8. Release | Full tests, security review, production images, v1.0.0 | Planned |

Details and exit criteria: [`docs/ROADMAP.md`](docs/ROADMAP.md).

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md), the
[Code of Conduct](CODE_OF_CONDUCT.md) and, for vulnerabilities, the [Security Policy](SECURITY.md).

## License

[MIT](LICENSE). AchievementHub is not affiliated with Valve, Sony, Microsoft, RetroAchievements or
any other platform mentioned. Product names are trademarks of their respective owners.
