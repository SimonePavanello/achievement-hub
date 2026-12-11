use std::collections::BTreeMap;

use ah_application::domain::{AuditEvent, AuditEventId, AuditTarget, UserId};
use ah_application::persistence::{AuditLog, RepositoryError};
use async_trait::async_trait;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error};

/// [`AuditLog`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgAuditLog {
    pool: PgPool,
}

impl PgAuditLog {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn event_from_row(row: &PgRow) -> Result<AuditEvent, RepositoryError> {
    let action: String = row.try_get("action").map_err(map_error)?;
    let target_type: Option<String> = row.try_get("target_type").map_err(map_error)?;
    let target_id: Option<String> = row.try_get("target_id").map_err(map_error)?;
    let actor: Option<Uuid> = row.try_get("actor_user_id").map_err(map_error)?;
    let Json(metadata): Json<BTreeMap<String, String>> =
        row.try_get("metadata").map_err(map_error)?;
    Ok(AuditEvent {
        id: AuditEventId::from_uuid(row.try_get("id").map_err(map_error)?),
        occurred_at: row.try_get("occurred_at").map_err(map_error)?,
        action: action.parse().map_err(|error| corrupt("action", error))?,
        actor: actor.map(UserId::from_uuid),
        target: target_type
            .zip(target_id)
            .map(|(kind, id)| AuditTarget { kind, id }),
        ip: row.try_get("ip").map_err(map_error)?,
        user_agent: row.try_get("user_agent").map_err(map_error)?,
        metadata,
    })
}

#[async_trait]
impl AuditLog for PgAuditLog {
    async fn record(&self, event: &AuditEvent) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO audit_log (id, occurred_at, action, actor_user_id, target_type,
                                    target_id, ip, user_agent, metadata)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(event.id.as_uuid())
        .bind(event.occurred_at)
        .bind(event.action.as_str())
        .bind(event.actor.map(|actor| actor.as_uuid()))
        .bind(event.target.as_ref().map(|target| target.kind.as_str()))
        .bind(event.target.as_ref().map(|target| target.id.as_str()))
        .bind(&event.ip)
        .bind(&event.user_agent)
        .bind(Json(&event.metadata))
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn recent(&self, limit: u32) -> Result<Vec<AuditEvent>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT id, occurred_at, action, actor_user_id, target_type, target_id, ip,
                    user_agent, metadata
             FROM audit_log ORDER BY occurred_at DESC, id DESC LIMIT $1",
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter().map(event_from_row).collect()
    }
}
