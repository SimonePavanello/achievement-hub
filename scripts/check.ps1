# Runs the same checks as CI using only Docker (no Rust or Node needed on the host).
#
#   .\scripts\check.ps1          # everything
#   .\scripts\check.ps1 rust     # backend only
#   .\scripts\check.ps1 web      # frontend only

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

function Invoke-Step {
    param([string]$Name, [string]$Service, [string]$Command)
    Write-Host "== $Name" -ForegroundColor Cyan
    docker compose run --rm $Service sh -c $Command
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit code $LASTEXITCODE)." }
}

if ($Target -in @("all", "rust")) {
    Invoke-Step "Rust: fmt, clippy, tests (with PostgreSQL)" "rust" `
        "cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked -- --include-ignored"
}

if ($Target -in @("all", "web")) {
    Invoke-Step "Web: lint, types, tests, build" "node" `
        "npm ci --no-audit --no-fund && npm run lint && npm run typecheck && npm test && npm run build"
}

Write-Host "All checks passed." -ForegroundColor Green
