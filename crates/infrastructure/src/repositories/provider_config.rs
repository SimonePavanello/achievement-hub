use std::time::Duration;

use ah_application::domain::ProviderId;
use ah_application::persistence::{
    ProviderConfigOverrides, ProviderConfigRepository, RepositoryError,
};
use ah_application::provider_sdk::RateLimitPolicy;
use async_trait::async_trait;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use super::{corrupt, map_error, to_i32, to_u32};

const COLUMNS: &str = "provider_id, enabled, sync_interval_minutes, rate_limit_max_requests, \
                       rate_limit_window_seconds, rate_limit_daily_cap";

/// [`ProviderConfigRepository`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgProviderConfigRepository {
    pool: PgPool,
}

impl PgProviderConfigRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn overrides_from_row(row: &PgRow) -> Result<ProviderConfigOverrides, RepositoryError> {
    let optional = |column: &str| -> Result<Option<u32>, RepositoryError> {
        row.try_get::<Option<i32>, _>(column)
            .map_err(map_error)?
            .map(|value| to_u32(column, i64::from(value)))
            .transpose()
    };
    let interval_minutes = optional("sync_interval_minutes")?;
    let max_requests = optional("rate_limit_max_requests")?;
    let window_seconds = optional("rate_limit_window_seconds")?;
    let daily_cap = optional("rate_limit_daily_cap")?;

    Ok(ProviderConfigOverrides {
        provider: ProviderId::new(row.try_get::<String, _>("provider_id").map_err(map_error)?)
            .map_err(|error| corrupt("provider_id", error))?,
        enabled: row.try_get("enabled").map_err(map_error)?,
        sync_interval: interval_minutes.map(|minutes| Duration::from_secs(u64::from(minutes) * 60)),
        rate_limit: max_requests
            .zip(window_seconds)
            .map(|(max_requests, seconds)| RateLimitPolicy {
                max_requests,
                per: Duration::from_secs(u64::from(seconds)),
                daily_cap,
            }),
    })
}

fn whole(name: &str, value: u64) -> Result<i32, RepositoryError> {
    to_i32(
        name,
        u32::try_from(value)
            .map_err(|_| RepositoryError::Invalid(format!("{name} is too large")))?,
    )
}

#[async_trait]
impl ProviderConfigRepository for PgProviderConfigRepository {
    async fn get(
        &self,
        provider: &ProviderId,
    ) -> Result<Option<ProviderConfigOverrides>, RepositoryError> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM provider_configurations WHERE provider_id = $1"
        ))
        .bind(provider.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;
        row.as_ref().map(overrides_from_row).transpose()
    }

    async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM provider_configurations ORDER BY provider_id"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter().map(overrides_from_row).collect()
    }

    async fn upsert(&self, overrides: &ProviderConfigOverrides) -> Result<(), RepositoryError> {
        let interval = overrides
            .sync_interval
            .map(|interval| whole("sync_interval_minutes", interval.as_secs() / 60))
            .transpose()?;
        let limit = overrides.rate_limit;
        let max_requests = limit
            .map(|limit| to_i32("rate_limit_max_requests", limit.max_requests))
            .transpose()?;
        let window = limit
            .map(|limit| whole("rate_limit_window_seconds", limit.per.as_secs()))
            .transpose()?;
        let daily_cap = limit
            .and_then(|limit| limit.daily_cap)
            .map(|cap| to_i32("rate_limit_daily_cap", cap))
            .transpose()?;

        sqlx::query(
            "INSERT INTO provider_configurations
                 (provider_id, enabled, sync_interval_minutes, rate_limit_max_requests,
                  rate_limit_window_seconds, rate_limit_daily_cap)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (provider_id) DO UPDATE SET
                 enabled = EXCLUDED.enabled,
                 sync_interval_minutes = EXCLUDED.sync_interval_minutes,
                 rate_limit_max_requests = EXCLUDED.rate_limit_max_requests,
                 rate_limit_window_seconds = EXCLUDED.rate_limit_window_seconds,
                 rate_limit_daily_cap = EXCLUDED.rate_limit_daily_cap,
                 updated_at = now()",
        )
        .bind(overrides.provider.as_str())
        .bind(overrides.enabled)
        .bind(interval)
        .bind(max_requests)
        .bind(window)
        .bind(daily_cap)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }
}
