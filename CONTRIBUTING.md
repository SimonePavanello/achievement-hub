# Contributing to AchievementHub

Thanks for your interest in AchievementHub! Bug reports, documentation fixes, mappings, provider
research and code are all welcome.

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

* Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). The layering rules and the domain principles
  are not optional.
* For a new provider, read [`docs/PROVIDER_INTEGRATION.md`](docs/PROVIDER_INTEGRATION.md) and open
  a **Provider request** issue first. Integrations that rely on scraping, undocumented endpoints,
  session cookies or another app's credentials will not be merged.
* For larger changes, open an issue to agree on the approach before writing code.

## Project principles

1. **Never invent data.** Missing provider data is `Unavailable`, `Unsupported` or `NotSynced`
   (`Field<T>`), never `0`, `""` or a guessed value.
2. **Never add up different metrics.** Gamerscore, RetroAchievements points and RetroPoints, and
   PlayStation trophy grades stay separate.
3. **The core is provider-agnostic.** No provider-specific branches, columns or types outside the
   adapters.
4. **Providers fail independently.** One provider's outage must not affect the others.
5. **Secrets stay secret.** No secrets in logs, errors, fixtures, the frontend or the repository.

## Development setup

### Option A: Docker only (recommended)

The only requirement is **Docker with Docker Compose**. Rust and Node run inside containers from
the `dev` profile of `docker-compose.yml`. Their caches and build output live in Docker volumes,
so nothing is installed on your machine and nothing is written into the source tree.

```sh
cp .env.example .env                 # set POSTGRES_PASSWORD (and the matching DATABASE_URL)

# Run the whole application
docker compose up -d --build         # UI on http://localhost:3000

# Run every CI check (fmt, clippy, Rust tests with PostgreSQL, web lint/types/tests/build)
./scripts/check.sh                   # Linux/macOS
.\scripts\check.ps1                  # Windows PowerShell
./scripts/check.sh rust              # or only "rust" / "web"
```

Individual commands:

```sh
docker compose run --rm rust cargo fmt --all
docker compose run --rm rust cargo clippy --workspace --all-targets -- -D warnings
docker compose run --rm rust cargo test --workspace -- --include-ignored
docker compose run --rm node sh -c "npm ci && npm test"
```

The first run downloads the images and compiles all dependencies, which takes a few minutes.
Later runs reuse the cached volumes. `docker compose down` stops the stack. Add `--volumes` only
if you also want to delete the database and the caches.

### Option B: native toolchains

Requirements:

* Rust stable (see `rust-toolchain.toml`). The minimum supported version is 1.85.
* Node.js 26 or newer, with npm.
* Docker with Docker Compose, for PostgreSQL.

```sh
cp .env.example .env              # set POSTGRES_PASSWORD and the matching DATABASE_URL
docker compose up -d postgres     # database only

cargo run --bin achievement-hub   # API on http://127.0.0.1:8080

cd web
npm ci
npm run dev                       # UI on http://localhost:3000
```

> **Windows note.** The Rust MSVC toolchain needs the Visual Studio C++ Build Tools. With Smart App
> Control enabled, Windows may block unsigned native binaries (cargo build scripts, Vite's rolldown
> binding). Option A avoids both issues.

## Checks

Run these before opening a pull request. CI runs the same checks. With Docker, `scripts/check.sh`
(or `scripts\check.ps1`) runs all of them. Natively:

```sh
# Rust
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# PostgreSQL integration tests (needs the database from docker compose)
cargo test --workspace -- --include-ignored

# Web
cd web
npm run lint
npm run typecheck
npm test
npm run build
```

## Tests

* Domain and application logic: unit tests next to the code.
* HTTP: router tests in `crates/api/tests` with fake ports. No network, no database.
* Database: integration tests marked `#[ignore = "requires PostgreSQL ..."]`. CI and
  `scripts/check.*` run them against a dedicated test database. To run them natively, point
  `DATABASE_URL` at a disposable database, never at data you care about.
* Provider adapters: recorded, **scrubbed** fixtures only. Tests never call real provider APIs.
* Web: Vitest and Testing Library, `*.test.ts(x)` next to the code.

## Commits and pull requests

* Keep pull requests focused. One logical change per PR.
* Write commit messages in the imperative mood ("Add Steam OpenID callback"). Conventional
  Commits prefixes (`feat:`, `fix:`, `docs:` …) are welcome but not required.
* Update `CHANGELOG.md` under **Unreleased** for user-visible changes.
* Update the documentation and `.env.example` when you change behaviour or configuration.
* Fill in the pull request template checklist.

## Database migrations

See [`migrations/README.md`](migrations/README.md). Migrations are forward-only and immutable once
merged.

## Collection mappings

Mapping files (Milestone 6) must reference provider achievement IDs (API names), never display
names. They must be built from the provider's real achievement schema. Include the source you
verified them against in the pull request.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
