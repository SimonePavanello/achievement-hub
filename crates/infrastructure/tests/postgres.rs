//! Integration tests against a real PostgreSQL instance.
//!
//! Ignored by default. Run them with a database available:
//!
//! ```sh
//! docker compose up -d postgres
//! DATABASE_URL=postgres://achievement_hub:achievement_hub@localhost:5432/achievement_hub \
//!   cargo test -p ah-infrastructure -- --include-ignored
//! ```
//!
//! CI runs them against a PostgreSQL service container.

use ah_application::system::HealthProbe;
use ah_infrastructure::config::Settings;
use ah_infrastructure::database::{self, PostgresHealthProbe};

fn settings_from_env() -> Settings {
    let url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must point to a PostgreSQL database for integration tests");
    Settings::from_lookup(|key: &str| match key {
        "DATABASE_URL" => Some(url.clone()),
        "AH_DATABASE_CONNECT_ATTEMPTS" => Some("3".to_owned()),
        _ => None,
    })
    .expect("valid settings")
}

#[tokio::test]
#[ignore = "requires PostgreSQL (set DATABASE_URL)"]
async fn connects_migrates_and_reports_healthy() {
    let settings = settings_from_env();

    let pool = database::connect(&settings.database)
        .await
        .expect("connects to PostgreSQL");
    database::migrate(&pool).await.expect("applies migrations");
    // Applying migrations is idempotent.
    database::migrate(&pool)
        .await
        .expect("re-applying migrations is a no-op");

    let probe = PostgresHealthProbe::new(pool.clone());
    assert_eq!(probe.check().await, Ok(()));

    pool.close().await;
}
