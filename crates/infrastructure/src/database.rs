//! PostgreSQL connectivity: pool creation, embedded migrations and the readiness probe.

use std::time::Duration;

use ah_application::system::{HealthProbe, ProbeError};
use async_trait::async_trait;
use secrecy::ExposeSecret;
use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::PgPoolOptions;

use crate::config::DatabaseSettings;

/// Migrations embedded into the binary at compile time from the repository's `migrations/`
/// directory. See `migrations/README.md` for conventions.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Longest pause between two connection attempts at startup.
const MAX_CONNECT_BACKOFF: Duration = Duration::from_secs(10);

fn pool_options(settings: &DatabaseSettings) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(settings.max_connections)
        .acquire_timeout(settings.acquire_timeout)
}

/// Connects to PostgreSQL, retrying with exponential backoff.
///
/// Containers often start before the database accepts connections; retrying here avoids a
/// crash loop. After `connect_attempts` failures the last error is returned.
pub async fn connect(settings: &DatabaseSettings) -> Result<PgPool, sqlx::Error> {
    let mut attempt: u32 = 1;
    loop {
        match pool_options(settings)
            .connect(settings.url.expose_secret())
            .await
        {
            Ok(pool) => return Ok(pool),
            Err(err) if attempt < settings.connect_attempts => {
                let delay = backoff_delay(attempt);
                tracing::warn!(
                    attempt,
                    max_attempts = settings.connect_attempts,
                    retry_in_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                    error = %err,
                    "PostgreSQL is not reachable yet"
                );
                tokio::time::sleep(delay).await;
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

/// `500 ms × 2^(attempt - 1)`, capped at [`MAX_CONNECT_BACKOFF`].
fn backoff_delay(attempt: u32) -> Duration {
    let exponent = attempt.saturating_sub(1).min(10);
    Duration::from_millis(500u64.saturating_mul(1u64 << exponent)).min(MAX_CONNECT_BACKOFF)
}

/// Applies pending embedded migrations.
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}

/// Readiness probe for PostgreSQL.
pub struct PostgresHealthProbe {
    pool: PgPool,
}

impl PostgresHealthProbe {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl HealthProbe for PostgresHealthProbe {
    fn name(&self) -> &'static str {
        "database"
    }

    async fn check(&self) -> Result<(), ProbeError> {
        match sqlx::query("SELECT 1").execute(&self.pool).await {
            Ok(_) => Ok(()),
            Err(err) => {
                // Log the detailed cause; expose only a generic message.
                tracing::warn!(error = %err, "database health check failed");
                Err(ProbeError::new("database unreachable"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_exponentially_and_is_capped() {
        assert_eq!(backoff_delay(1), Duration::from_millis(500));
        assert_eq!(backoff_delay(2), Duration::from_millis(1_000));
        assert_eq!(backoff_delay(3), Duration::from_millis(2_000));
        assert_eq!(backoff_delay(5), Duration::from_millis(8_000));
        assert_eq!(backoff_delay(6), MAX_CONNECT_BACKOFF);
        assert_eq!(backoff_delay(u32::MAX), MAX_CONNECT_BACKOFF);
    }

    #[tokio::test]
    async fn probe_reports_a_sanitized_error_when_the_database_is_unreachable() {
        // Port 1 on localhost refuses connections; no PostgreSQL is needed for this test.
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_secs(2))
            .connect_lazy("postgres://probe-user:probe-secret@127.0.0.1:1/achievement_hub")
            .expect("URL is valid");

        let result = PostgresHealthProbe::new(pool).check().await;

        assert_eq!(result, Err(ProbeError::new("database unreachable")));
    }
}
