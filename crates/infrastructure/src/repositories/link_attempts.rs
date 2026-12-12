use ah_application::domain::{LinkAttemptId, ProviderId, UserId};
use ah_application::persistence::{LinkAttempt, LinkAttemptRepository, RepositoryError};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use url::Url;
use uuid::Uuid;

use super::{corrupt, map_error};

/// [`LinkAttemptRepository`] backed by PostgreSQL. States are stored as hashes only.
#[derive(Debug, Clone)]
pub struct PgLinkAttemptRepository {
    pool: PgPool,
}

impl PgLinkAttemptRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn attempt_from_row(row: &PgRow) -> Result<LinkAttempt, RepositoryError> {
    let provider: String = row.try_get("provider_id").map_err(map_error)?;
    let callback: String = row.try_get("callback_url").map_err(map_error)?;
    Ok(LinkAttempt {
        id: LinkAttemptId::from_uuid(row.try_get::<Uuid, _>("id").map_err(map_error)?),
        user_id: UserId::from_uuid(row.try_get::<Uuid, _>("user_id").map_err(map_error)?),
        provider: ProviderId::new(provider).map_err(|error| corrupt("provider_id", error))?,
        callback_url: Url::parse(&callback).map_err(|error| corrupt("callback_url", error))?,
        created_at: row.try_get("created_at").map_err(map_error)?,
        expires_at: row.try_get("expires_at").map_err(map_error)?,
    })
}

#[async_trait]
impl LinkAttemptRepository for PgLinkAttemptRepository {
    async fn insert(
        &self,
        attempt: &LinkAttempt,
        state_hash: &[u8],
    ) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO link_attempts (id, user_id, provider_id, state_hash, callback_url,
                                        created_at, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(attempt.id.as_uuid())
        .bind(attempt.user_id.as_uuid())
        .bind(attempt.provider.as_str())
        .bind(state_hash)
        .bind(attempt.callback_url.as_str())
        .bind(attempt.created_at)
        .bind(attempt.expires_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn take(
        &self,
        user: UserId,
        provider: &ProviderId,
        state_hash: &[u8],
    ) -> Result<Option<LinkAttempt>, RepositoryError> {
        let row = sqlx::query(
            "DELETE FROM link_attempts
             WHERE state_hash = $1 AND user_id = $2 AND provider_id = $3
             RETURNING id, user_id, provider_id, callback_url, created_at, expires_at",
        )
        .bind(state_hash)
        .bind(user.as_uuid())
        .bind(provider.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;
        row.as_ref().map(attempt_from_row).transpose()
    }

    async fn delete_expired(&self, now: DateTime<Utc>) -> Result<u64, RepositoryError> {
        let result = sqlx::query("DELETE FROM link_attempts WHERE expires_at <= $1")
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(map_error)?;
        Ok(result.rows_affected())
    }
}
