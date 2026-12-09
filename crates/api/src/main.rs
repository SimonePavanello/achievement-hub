//! AchievementHub API server: composition root.
//!
//! Loads configuration, initializes telemetry, connects to PostgreSQL, applies migrations, wires
//! adapters into use cases and serves HTTP until SIGINT or SIGTERM.

use std::sync::Arc;
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router, catalog};
use ah_application::system::{HealthProbe, SystemStatusService};
use ah_infrastructure::config::Settings;
use ah_infrastructure::database::{self, PostgresHealthProbe};
use ah_infrastructure::telemetry;
use anyhow::Context;

/// Upper bound for a single readiness probe.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // A `.env` file is a local-development convenience; deployments use real environment variables.
    let _ = dotenvy::dotenv();

    let settings = Settings::from_env().context("invalid configuration")?;
    telemetry::init(&settings.telemetry).context("failed to initialize telemetry")?;

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        "starting AchievementHub API"
    );

    let pool = database::connect(&settings.database)
        .await
        .context("failed to connect to PostgreSQL")?;

    if settings.database.run_migrations {
        database::migrate(&pool)
            .await
            .context("failed to apply database migrations")?;
        tracing::info!("database migrations are up to date");
    }

    let providers = catalog::provider_registry().context("invalid provider catalog")?;
    tracing::info!(providers = providers.len(), "provider registry loaded");

    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(PostgresHealthProbe::new(pool.clone()))];
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, PROBE_TIMEOUT)),
        providers: Arc::new(providers),
    };
    let http = HttpConfig::from_origins(&settings.server.cors_allowed_origins)
        .context("invalid AH_CORS_ALLOWED_ORIGINS")?;
    let app = build_router(state, &http);

    let address = settings.server.bind_address;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("failed to bind {address}"))?;
    tracing::info!(%address, "listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP server error")?;

    pool.close().await;
    tracing::info!("shutdown complete");
    Ok(())
}

/// Resolves on Ctrl+C, or on SIGTERM on Unix (sent by `docker stop`).
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }

    tracing::info!("shutdown signal received, draining connections");
}
