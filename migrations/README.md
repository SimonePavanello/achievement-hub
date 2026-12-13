# Database migrations

SQL migrations for PostgreSQL, applied by SQLx. They are embedded into the API binary at compile
time (`ah_infrastructure::database::MIGRATOR`) and applied at startup when
`AH_DATABASE_RUN_MIGRATIONS=true` (the default).

| Migration | Content |
|-----------|---------|
| `20261209120000_core_schema.sql` | Users, gaming accounts, games, provider games, achievements, unlocks, game progress, sync runs (Milestone 2b) |
| `20261210090000_credentials_and_provider_config.sql` | Encrypted credential columns on gaming accounts, provider configuration overrides (Milestone 2c) |
| `20261211090000_accounts_sessions_audit.sql` | User roles, sessions (token hashes only), audit log (Milestone 2d) |
| `20261212090000_link_attempts.sql` | Pending account links: single-use state hashes bound to a user (Milestone 3b) |
| `20261212120000_sync_jobs.sql` | Synchronization queue: one queued or running job per account, with a lease (Milestone 3c) |
| `20261213120000_completion_awards.sql` | The highest completion award per account and game (Milestone 4c) |

The relational model is described in `docs/ARCHITECTURE.md` §6.2.

## Conventions

* File name: `<YYYYMMDDHHMMSS>_<snake_case_description>.sql`. Create files with
  `sqlx migrate add <description>` (needs `cargo install sqlx-cli --no-default-features --features postgres`).
* Migrations are **forward-only and immutable** once merged. Fix mistakes with a new migration.
* Every migration must be safe to run on a populated database used by self-hosters: no data loss
  without an explicit, documented migration path.
* Provider identifiers are stored as `TEXT`. Never add provider-specific columns to core tables;
  use the `provider_metadata JSONB` column instead.
* Secrets are stored only as ciphertext (`BYTEA`) together with the ID of the key that encrypted them.
* Name constraints explicitly (`pk_*`, `fk_*`, `uq_*`, `ck_*`, `ix_*`) so error handling can rely on
  them (for example `RepositoryError::Conflict("uq_users_email")`).

## Testing

Repository integration tests (`crates/infrastructure/tests`) apply all migrations to the database
in `DATABASE_URL`. `scripts/check.ps1` and `scripts/check.sh` point them at a separate
`<POSTGRES_DB>_test` database that they drop and recreate on every run, so editing a migration
that is not merged yet never conflicts with your development database. If you apply an unmerged
migration to your development database and then change it, reset that database with
`docker compose down --volumes`.
