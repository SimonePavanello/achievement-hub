//! AchievementHub API server: composition root.
//!
//! Loads configuration, initializes telemetry, connects to PostgreSQL, applies migrations, wires
//! adapters into use cases and serves HTTP until SIGINT or SIGTERM.

use std::sync::Arc;
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router, catalog};
use ah_application::provider_config::ProviderSettingsService;
use ah_application::system::{HealthProbe, SystemStatusService};
use ah_infrastructure::config::Settings;
use ah_infrastructure::crypto::AesGcmCipher;
use ah_infrastructure::database::{self, PostgresHealthProbe};
use ah_infrastructure::instance_settings::EnvInstanceSettings;
use ah_infrastructure::repositories::PgProviderConfigRepository;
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

    let providers = Arc::new(catalog::provider_registry().context("invalid provider catalog")?);
    tracing::info!(providers = providers.len(), "provider registry loaded");

    // Only the instance settings that providers declare are read from the environment.
    let instance_settings = EnvInstanceSettings::from_env(
        providers
            .descriptors()
            .flat_map(|descriptor| &descriptor.instance_settings)
            .map(|setting| setting.key.as_str()),
    );
    let provider_settings = Arc::new(ProviderSettingsService::new(
        providers.clone(),
        Arc::new(PgProviderConfigRepository::new(pool.clone())),
        Arc::new(instance_settings),
    ));
    log_provider_setup(&provider_settings).await;

    // Credentials are encrypted with AES-256-GCM; providers that need stored credentials refuse
    // to link accounts without a key.
    let cipher = AesGcmCipher::new(&settings.encryption);
    if cipher.is_configured() {
        tracing::info!(cipher = ?cipher, "credential encryption enabled");
    } else {
        tracing::warn!(
            "AH_ENCRYPTION_KEY is not set: accounts that need stored credentials cannot be linked"
        );
    }

    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(PostgresHealthProbe::new(pool.clone()))];
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, PROBE_TIMEOUT)),
        providers,
        provider_settings,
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

/// Logs, for every provider that can be integrated, whether this instance is ready for it.
async fn log_provider_setup(settings: &ProviderSettingsService) {
    match settings.all().await {
        Ok(setups) => {
            for setup in setups
                .iter()
                .filter(|setup| !setup.missing_settings.is_empty())
            {
                tracing::info!(
                    provider = %setup.provider,
                    missing = ?setup.missing_settings,
                    "provider is not configured on this instance"
                );
            }
        }
        Err(error) => tracing::warn!(error = %error, "could not read provider configuration"),
    }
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
