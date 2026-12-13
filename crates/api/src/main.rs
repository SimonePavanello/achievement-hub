//! AchievementHub API server: composition root.
//!
//! Loads configuration, initializes telemetry, connects to PostgreSQL, applies migrations, wires
//! adapters into use cases and serves HTTP until SIGINT or SIGTERM.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ah_api::{AppState, HttpConfig, build_router, catalog};
use ah_application::accounts::AccountService;
use ah_application::auth::{AuthService, AuthSettings};
use ah_application::collections::CollectionCatalog;
use ah_application::domain::SessionPolicy;
use ah_application::linking::LinkingService;
use ah_application::persistence::{AuditLog, GamingAccountRepository};
use ah_application::progress::ProgressQueries;
use ah_application::provider_config::{InstanceSettingSource, ProviderSettingsService};
use ah_application::secrets::{CredentialVault, SecretCipher};
use ah_application::sync::{
    SyncEngine, SyncScheduler, SyncService, SyncSettings, run_scheduler, run_worker,
};
use ah_application::system::{HealthProbe, SystemStatusService};
use ah_infrastructure::collections;
use ah_infrastructure::config::Settings;
use ah_infrastructure::crypto::AesGcmCipher;
use ah_infrastructure::database::{self, PostgresHealthProbe};
use ah_infrastructure::http;
use ah_infrastructure::instance_settings::EnvInstanceSettings;
use ah_infrastructure::passwords::{Argon2Hasher, RandomSessionTokens};
use ah_infrastructure::repositories::{
    PgAuditLog, PgGamingAccountRepository, PgLinkAttemptRepository, PgProgressRepository,
    PgProviderConfigRepository, PgSessionRepository, PgSyncJobRepository, PgSyncRunRepository,
    PgUserRepository,
};
use ah_infrastructure::telemetry;
use ah_provider_retroachievements::{RetroAchievementsConfig, RetroAchievementsProvider};
use ah_provider_steam::{SteamConfig, SteamProvider};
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

    // Adapters share one outbound client: HTTPS only, no redirects, timeouts, an identifying
    // user agent.
    let http = http::provider_client().context("failed to build the outbound HTTP client")?;
    let steam_key = EnvInstanceSettings::from_env([ah_provider_steam::API_KEY_SETTING])
        .get(ah_provider_steam::API_KEY_SETTING);
    let steam = Arc::new(SteamProvider::new(
        http.clone(),
        SteamConfig::new(steam_key),
    ));
    let retro_key = EnvInstanceSettings::from_env([ah_provider_retroachievements::API_KEY_SETTING])
        .get(ah_provider_retroachievements::API_KEY_SETTING);
    let retroachievements = Arc::new(RetroAchievementsProvider::new(
        http,
        RetroAchievementsConfig::new(retro_key),
    ));
    let providers = Arc::new(
        catalog::provider_registry(steam, retroachievements).context("invalid provider catalog")?,
    );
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
    let cipher = Arc::new(AesGcmCipher::new(&settings.encryption));
    if cipher.is_configured() {
        tracing::info!(cipher = ?cipher, "credential encryption enabled");
    } else {
        tracing::warn!(
            "AH_ENCRYPTION_KEY is not set: accounts that need stored credentials cannot be linked"
        );
    }

    let audit: Arc<dyn AuditLog> = Arc::new(PgAuditLog::new(pool.clone()));
    let auth_config = &settings.auth;
    let session_policy = SessionPolicy {
        lifetime: chrono::TimeDelta::days(auth_config.session_lifetime_days.into()),
        idle_timeout: chrono::TimeDelta::days(auth_config.session_idle_days.into()),
        ..SessionPolicy::DEFAULT
    };
    let auth = Arc::new(AuthService::new(
        Arc::new(PgUserRepository::new(pool.clone())),
        Arc::new(PgSessionRepository::new(pool.clone())),
        Arc::new(tokio::task::spawn_blocking(Argon2Hasher::new).await?),
        Arc::new(RandomSessionTokens),
        audit.clone(),
        AuthSettings {
            registration_open: auth_config.registration_open,
            session_policy,
        },
    ));
    log_auth_status(&auth, auth_config.trust_forwarded_for).await;
    let gaming_accounts: Arc<dyn GamingAccountRepository> =
        Arc::new(PgGamingAccountRepository::new(pool.clone()));
    let accounts = Arc::new(AccountService::new(gaming_accounts.clone(), audit.clone()));

    // Linking through the provider's sign-in page needs the public URL of the web UI.
    let public_url = settings.server.public_url.clone();
    match &public_url {
        Some(url) => tracing::info!(%url, "accounts link back to this public URL"),
        None => tracing::warn!(
            "AH_PUBLIC_URL is not set: accounts that link through a sign-in page cannot be linked"
        ),
    }
    let linking = Arc::new(LinkingService::new(
        providers.clone(),
        provider_settings.clone(),
        gaming_accounts.clone(),
        Arc::new(PgLinkAttemptRepository::new(pool.clone())),
        Arc::new(CredentialVault::new(
            cipher.clone(),
            gaming_accounts.clone(),
        )),
        Arc::new(RandomSessionTokens),
        audit.clone(),
        public_url,
    ));

    let progress_repository = Arc::new(PgProgressRepository::new(pool.clone()));
    // Collections (one provider game bundling several games) split by the bundled mappings.
    let collections = Arc::new(
        CollectionCatalog::new(collections::bundled()?)
            .context("a bundled collection mapping is invalid")?,
    );
    tracing::info!(mappings = collections.len(), "collection mappings loaded");
    let progress = Arc::new(
        ProgressQueries::new(
            providers.clone(),
            gaming_accounts.clone(),
            progress_repository.clone(),
        )
        .with_collections(collections),
    );

    // Synchronization: a queue in PostgreSQL, one worker and a scheduler in this process.
    let sync_jobs = Arc::new(PgSyncJobRepository::new(pool.clone()));
    let sync_runs = Arc::new(PgSyncRunRepository::new(pool.clone()));
    let wake = Arc::new(tokio::sync::Notify::new());
    let sync = Arc::new(SyncService::new(
        providers.clone(),
        provider_settings.clone(),
        gaming_accounts.clone(),
        sync_jobs.clone(),
        sync_runs.clone(),
        wake.clone(),
    ));
    let engine = Arc::new(SyncEngine::new(
        providers.clone(),
        provider_settings.clone(),
        gaming_accounts.clone(),
        progress_repository.clone(),
        sync_runs,
        sync_jobs.clone(),
        Arc::new(CredentialVault::new(
            cipher.clone(),
            gaming_accounts.clone(),
        )),
        SyncSettings {
            locale: Some(settings.sync.locale.clone()),
            ..SyncSettings::default()
        },
    ));
    let scheduler = Arc::new(SyncScheduler::new(
        providers.clone(),
        provider_settings.clone(),
        sync_jobs,
    ));
    let (stop_sync, sync_shutdown) = tokio::sync::watch::channel(false);
    let background = if settings.sync.enabled {
        tracing::info!(locale = %settings.sync.locale, "background synchronization enabled");
        vec![
            tokio::spawn(run_worker(engine, wake.clone(), sync_shutdown.clone())),
            tokio::spawn(run_scheduler(scheduler, wake, sync_shutdown)),
        ]
    } else {
        tracing::warn!("AH_SYNC_ENABLED=false: nothing is synchronized in the background");
        Vec::new()
    };

    let probes: Vec<Arc<dyn HealthProbe>> = vec![Arc::new(PostgresHealthProbe::new(pool.clone()))];
    let state = AppState {
        system: Arc::new(SystemStatusService::new(probes, PROBE_TIMEOUT)),
        providers,
        provider_settings,
        auth,
        accounts,
        linking,
        sync,
        progress,
        audit,
        trust_forwarded_for: auth_config.trust_forwarded_for,
    };
    let http = HttpConfig::from_origins(&settings.server.cors_allowed_origins)
        .context("invalid AH_CORS_ALLOWED_ORIGINS")?;
    let app = build_router(state, &http);

    let address = settings.server.bind_address;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("failed to bind {address}"))?;
    tracing::info!(%address, "listening");

    // The peer address feeds rate limiting and the audit log.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("HTTP server error")?;

    // Let the sync worker stop between two games; its job then waits in the queue.
    let _ = stop_sync.send(true);
    for task in background {
        if tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .is_err()
        {
            tracing::warn!("a background task did not stop in time");
        }
    }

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

/// Logs how the instance accepts accounts.
async fn log_auth_status(auth: &AuthService, trust_forwarded_for: bool) {
    match auth.status().await {
        Ok(status) if status.setup_required => tracing::info!(
            "no user exists yet: the first account registered becomes the administrator"
        ),
        Ok(status) => tracing::info!(
            registration_open = status.registration_open,
            "accounts are enabled"
        ),
        Err(error) => tracing::warn!(error = %error, "could not read the account status"),
    }
    if trust_forwarded_for {
        tracing::info!(
            "client IPs are taken from X-Forwarded-For: expose the API only through the web app"
        );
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
