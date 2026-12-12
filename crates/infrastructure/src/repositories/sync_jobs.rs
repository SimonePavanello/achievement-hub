use ah_application::domain::{GamingAccountId, ProviderId, SyncJobId, SyncTrigger};
use ah_application::persistence::{RepositoryError, SyncJob, SyncJobRepository, SyncJobStatus};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error, to_u32};

const COLUMNS: &str = "id, gaming_account_id, trigger, status, attempts, run_after, last_error";

/// [`SyncJobRepository`] backed by PostgreSQL: a queue claimed with `FOR UPDATE SKIP LOCKED`.
#[derive(Debug, Clone)]
pub struct PgSyncJobRepository {
    pool: PgPool,
}

impl PgSyncJobRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn job_from_row(row: &PgRow) -> Result<SyncJob, RepositoryError> {
    let trigger: String = row.try_get("trigger").map_err(map_error)?;
    let status: String = row.try_get("status").map_err(map_error)?;
    let attempts: i32 = row.try_get("attempts").map_err(map_error)?;
    Ok(SyncJob {
        id: SyncJobId::from_uuid(row.try_get::<Uuid, _>("id").map_err(map_error)?),
        account_id: GamingAccountId::from_uuid(
            row.try_get::<Uuid, _>("gaming_account_id")
                .map_err(map_error)?,
        ),
        trigger: trigger.parse().map_err(|error| corrupt("trigger", error))?,
        status: match status.as_str() {
            "queued" => SyncJobStatus::Queued,
            "running" => SyncJobStatus::Running,
            other => return Err(corrupt("status", format!("unknown job status {other:?}"))),
        },
        attempts: to_u32("attempts", i64::from(attempts))?,
        run_after: row.try_get("run_after").map_err(map_error)?,
        last_error: row.try_get("last_error").map_err(map_error)?,
    })
}

#[async_trait]
impl SyncJobRepository for PgSyncJobRepository {
    async fn enqueue(
        &self,
        account_id: GamingAccountId,
        trigger: SyncTrigger,
        run_after: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<SyncJob, RepositoryError> {
        // A queued job moves earlier and becomes manual on request; a running one is joined.
        let row = sqlx::query(&format!(
            "INSERT INTO sync_jobs (id, gaming_account_id, trigger, status, attempts, run_after,
                                    created_at, updated_at)
             VALUES ($1, $2, $3, 'queued', 0, $4, $5, $5)
             ON CONFLICT (gaming_account_id) DO UPDATE SET
                 run_after = CASE WHEN sync_jobs.status = 'queued'
                                  THEN LEAST(sync_jobs.run_after, EXCLUDED.run_after)
                                  ELSE sync_jobs.run_after END,
                 trigger = CASE WHEN sync_jobs.status = 'queued' AND EXCLUDED.trigger = 'manual'
                                THEN 'manual' ELSE sync_jobs.trigger END,
                 updated_at = EXCLUDED.updated_at
             RETURNING {COLUMNS}"
        ))
        .bind(SyncJobId::new().as_uuid())
        .bind(account_id.as_uuid())
        .bind(trigger.as_str())
        .bind(run_after)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(map_error)?;
        job_from_row(&row)
    }

    async fn enqueue_due(
        &self,
        provider: &ProviderId,
        cutoff: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        let result = sqlx::query(
            "INSERT INTO sync_jobs (id, gaming_account_id, trigger, status, attempts, run_after,
                                    created_at, updated_at)
             SELECT gen_random_uuid(), account.id, 'scheduled', 'queued', 0, $3, $3, $3
             FROM gaming_accounts account
             WHERE account.provider_id = $1
               AND account.status = 'active'
               AND NOT EXISTS (
                   SELECT 1 FROM sync_runs run
                   WHERE run.gaming_account_id = account.id AND run.started_at > $2
               )
             ON CONFLICT (gaming_account_id) DO NOTHING",
        )
        .bind(provider.as_str())
        .bind(cutoff)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(result.rows_affected())
    }

    async fn claim(
        &self,
        now: DateTime<Utc>,
        lease_until: DateTime<Utc>,
    ) -> Result<Option<SyncJob>, RepositoryError> {
        let row = sqlx::query(&format!(
            "UPDATE sync_jobs
             SET status = 'running', attempts = attempts + 1, locked_until = $2, updated_at = $1
             WHERE id = (
                 SELECT id FROM sync_jobs
                 WHERE (status = 'queued' AND run_after <= $1)
                    OR (status = 'running' AND locked_until < $1)
                 ORDER BY run_after, id
                 LIMIT 1
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING {COLUMNS}"
        ))
        .bind(now)
        .bind(lease_until)
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;
        row.as_ref().map(job_from_row).transpose()
    }

    async fn extend_lease(
        &self,
        id: SyncJobId,
        lease_until: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        sqlx::query("UPDATE sync_jobs SET locked_until = $2 WHERE id = $1 AND status = 'running'")
            .bind(id.as_uuid())
            .bind(lease_until)
            .execute(&self.pool)
            .await
            .map_err(map_error)?;
        Ok(())
    }

    async fn reschedule(
        &self,
        id: SyncJobId,
        run_after: DateTime<Utc>,
        error: &str,
        now: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        let error: String = error.chars().take(1000).collect();
        sqlx::query(
            "UPDATE sync_jobs
             SET status = 'queued', run_after = $2, last_error = $3, locked_until = NULL,
                 updated_at = $4
             WHERE id = $1",
        )
        .bind(id.as_uuid())
        .bind(run_after)
        .bind(error)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn complete(&self, id: SyncJobId) -> Result<(), RepositoryError> {
        sqlx::query("DELETE FROM sync_jobs WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_error)?;
        Ok(())
    }

    async fn for_accounts(
        &self,
        accounts: &[GamingAccountId],
    ) -> Result<Vec<SyncJob>, RepositoryError> {
        let ids: Vec<Uuid> = accounts.iter().map(GamingAccountId::as_uuid).collect();
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM sync_jobs WHERE gaming_account_id = ANY($1)"
        ))
        .bind(ids)
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter().map(job_from_row).collect()
    }
}
