#!/usr/bin/env sh
# Runs the same checks as CI using only Docker (no Rust or Node needed on the host).
#
#   ./scripts/check.sh          # everything
#   ./scripts/check.sh rust     # backend only
#   ./scripts/check.sh web      # frontend only
set -eu

cd "$(dirname "$0")/.."
target="${1:-all}"

if [ ! -f .env ]; then
  echo "Missing .env. Create it with: cp .env.example .env (then set POSTGRES_PASSWORD)." >&2
  exit 1
fi

if [ "$target" = "all" ] || [ "$target" = "rust" ]; then
  echo "== Rust: fmt, clippy, tests (with PostgreSQL)"
  docker compose run --rm rust sh -c \
    "cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked -- --include-ignored"
fi

if [ "$target" = "all" ] || [ "$target" = "web" ]; then
  echo "== Web: lint, types, tests, build"
  docker compose run --rm node sh -c \
    "npm ci --no-audit --no-fund && npm run lint && npm run typecheck && npm test && npm run build"
fi

echo "All checks passed."
