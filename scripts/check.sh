#!/usr/bin/env sh
# Runs the same checks as CI using only Docker (no Rust or Node needed on the host).
#
#   ./scripts/check.sh          # everything
#   ./scripts/check.sh rust     # backend only
#   ./scripts/check.sh web      # frontend only
#
# Rust integration tests run against a separate database (<POSTGRES_DB>_test), recreated on
# every run, so they never touch your development data.
set -eu

cd "$(dirname "$0")/.."
target="${1:-all}"

if [ ! -f .env ]; then
  echo "Missing .env. Create it with: cp .env.example .env (then set POSTGRES_PASSWORD)." >&2
  exit 1
fi

if [ "$target" = "all" ] || [ "$target" = "rust" ]; then
  echo "== Rust: fmt, clippy, tests (with PostgreSQL)"
  docker compose up -d --wait postgres
  docker compose exec -T postgres sh -c \
    'dropdb --if-exists --force -U "$POSTGRES_USER" "${POSTGRES_DB}_test" && createdb -U "$POSTGRES_USER" "${POSTGRES_DB}_test"'
  docker compose run --rm rust sh -c \
    'cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && DATABASE_URL="$TEST_DATABASE_URL" cargo test --workspace --locked -- --include-ignored'
fi

if [ "$target" = "all" ] || [ "$target" = "web" ]; then
  echo "== Web: lint, types, tests, build"
  docker compose run --rm node sh -c \
    'npm ci --no-audit --no-fund && npm run lint && npm run typecheck && npm test && npm run build'
fi

echo "All checks passed."
