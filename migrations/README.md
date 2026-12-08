# Database migrations

SQL migrations for PostgreSQL, applied by SQLx. They are embedded into the API binary at compile
time (`ah_infrastructure::database::MIGRATOR`) and applied at startup when
`AH_DATABASE_RUN_MIGRATIONS=true` (the default).

Milestone 1 ships no schema yet. The first migrations arrive with the unified domain model in
Milestone 2 (see `docs/ARCHITECTURE.md` §6.2).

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
  them.
