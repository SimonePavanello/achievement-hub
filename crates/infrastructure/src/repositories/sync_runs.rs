use ah_application::domain::{GamingAccountId, SyncFailure, SyncRun, SyncRunId, SyncStats};
use ah_application::persistence::{RepositoryError, SyncRunRepository};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error, to_i32, to_u32};

const COLUMNS: &str = "id, gaming_account_id, trigger, mode, status, started_at, finished_at, \
                       games_synced, achievements_upserted, unlocks_recorded, api_calls, \
                       error_kind, error_message";

/// [`SyncRunRepository`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgSyncRunRepository {
    pool: PgPool,
}

impl PgSyncRunRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn run_from_row(row: &PgRow) -> Result<SyncRun, RepositoryError> {
    let text = |column: &str| row.try_get::<String, _>(column).map_err(map_error);
    let counter = |column: &str| {
        row.try_get::<i32, _>(column)
            .map_err(map_error)
            .and_then(|value| to_u32(column, i64::from(value)))
    };
    let error_kind: Option<String> = row.try_get("error_kind").map_err(map_error)?;
    let error_message: Option<String> = row.try_get("error_message").map_err(map_error)?;

    Ok(SyncRun {
        id: SyncRunId::from_uuid(row.try_get::<Uuid, _>("id").map_err(map_error)?),
        gaming_account_id: GamingAccountId::from_uuid(
            row.try_get::<Uuid, _>("gaming_account_id")
                .map_err(map_error)?,
        ),
        trigger: text("trigger")?
            .parse()
            .map_err(|error| corrupt("trigger", error))?,
        mode: text("mode")?
            .parse()
            .map_err(|error| corrupt("mode", error))?,
        status: text("status")?
            .parse()
            .map_err(|error| corrupt("status", error))?,
        started_at: row.try_get("started_at").map_err(map_error)?,
        finished_at: row.try_get("finished_at").map_err(map_error)?,
        stats: SyncStats {
            games_synced: counter("games_synced")?,
            achievements_upserted: counter("achievements_upserted")?,
            unlocks_recorded: counter("unlocks_recorded")?,
            api_calls: counter("api_calls")?,
        },
        failure: error_kind
            .zip(error_message)
            .map(|(kind, message)| SyncFailure { kind, message }),
    })
}

#[async_trait]
impl SyncRunRepository for PgSyncRunRepository {
    async fn start(&self, run: &SyncRun) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO sync_runs (id, gaming_account_id, trigger, mode, status, started_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(run.id.as_uuid())
        .bind(run.gaming_account_id.as_uuid())
        .bind(run.trigger.as_str())
        .bind(run.mode.as_str())
        .bind(run.status.as_str())
        .bind(run.started_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn finish(&self, run: &SyncRun) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE sync_runs
             SET status = $2, finished_at = $3, games_synced = $4, achievements_upserted = $5,
                 unlocks_recorded = $6, api_calls = $7, error_kind = $8, error_message = $9
             WHERE id = $1 AND status = 'running'",
        )
        .bind(run.id.as_uuid())
        .bind(run.status.as_str())
        .bind(run.finished_at)
        .bind(to_i32("games_synced", run.stats.games_synced)?)
        .bind(to_i32(
            "achievements_upserted",
            run.stats.achievements_upserted,
        )?)
        .bind(to_i32("unlocks_recorded", run.stats.unlocks_recorded)?)
        .bind(to_i32("api_calls", run.stats.api_calls)?)
        .bind(run.failure.as_ref().map(|failure| failure.kind.as_str()))
        .bind(run.failure.as_ref().map(|failure| failure.message.as_str()))
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }

    async fn recent(
        &self,
        account_id: GamingAccountId,
        limit: u32,
    ) -> Result<Vec<SyncRun>, RepositoryError> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM sync_runs WHERE gaming_account_id = $1
             ORDER BY started_at DESC, id DESC LIMIT $2"
        ))
        .bind(account_id.as_uuid())
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter().map(run_from_row).collect()
    }

    async fn abandon_running(
        &self,
        account_id: GamingAccountId,
        now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        let result = sqlx::query(
            "UPDATE sync_runs
             SET status = 'failed', finished_at = GREATEST($2, started_at),
                 error_kind = 'interrupted',
                 error_message = 'the synchronization stopped before it finished'
             WHERE gaming_account_id = $1 AND status = 'running'",
        )
        .bind(account_id.as_uuid())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(result.rows_affected())
    }

    async fn latest_full(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Option<DateTime<Utc>>, RepositoryError> {
        sqlx::query_scalar(
            "SELECT max(started_at) FROM sync_runs
             WHERE gaming_account_id = $1 AND mode = 'full'
               AND status IN ('succeeded', 'partial')",
        )
        .bind(account_id.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(map_error)
    }
}
