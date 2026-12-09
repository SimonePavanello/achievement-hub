# Runs the same checks as CI using only Docker (no Rust or Node needed on the host).
#
#   .\scripts\check.ps1          # everything
#   .\scripts\check.ps1 rust     # backend only
#   .\scripts\check.ps1 web      # frontend only
#
# Rust integration tests run against a separate database (<POSTGRES_DB>_test), recreated on
# every run, so they never touch your development data.

param(
    [ValidateSet("all", "rust", "web")]
    [string]$Target = "all"
)

# Do not set $ErrorActionPreference = "Stop": Windows PowerShell 5.1 would turn Docker's progress
# output on stderr into terminating errors. Failures are detected through $LASTEXITCODE instead.
Set-Location (Join-Path $PSScriptRoot "..") -ErrorAction Stop

if (-not (Test-Path ".env")) {
    throw "Missing .env. Create it with: Copy-Item .env.example .env (then set POSTGRES_PASSWORD)."
}

function Invoke-Checked {
    param([string]$Name, [scriptblock]$Command)
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit code $LASTEXITCODE)." }
}

if ($Target -in @("all", "rust")) {
    Write-Host "== Rust: fmt, clippy, tests (with PostgreSQL)" -ForegroundColor Cyan
    Invoke-Checked "Starting PostgreSQL" { docker compose up -d --wait postgres }
    Invoke-Checked "Resetting the test database" {
        docker compose exec -T postgres sh -c 'dropdb --if-exists --force -U "$POSTGRES_USER" "${POSTGRES_DB}_test" && createdb -U "$POSTGRES_USER" "${POSTGRES_DB}_test"'
    }
    Invoke-Checked "Rust checks" {
        docker compose run --rm rust sh -c 'cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && DATABASE_URL="$TEST_DATABASE_URL" cargo test --workspace --locked -- --include-ignored'
    }
}

if ($Target -in @("all", "web")) {
    Write-Host "== Web: lint, types, tests, build" -ForegroundColor Cyan
    Invoke-Checked "Web checks" {
        docker compose run --rm node sh -c 'npm ci --no-audit --no-fund && npm run lint && npm run typecheck && npm test && npm run build'
    }
}

Write-Host "All checks passed." -ForegroundColor Green
