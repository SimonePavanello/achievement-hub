//! Synchronization: the job queue, the engine that runs jobs, the scheduler that queues them,
//! and the service behind the "sync now" button.
//!
//! * [`SyncEngine`] runs one job at a time ([`run_worker`] loops over the queue).
//! * [`SyncScheduler`] queues accounts whose provider interval has passed ([`run_scheduler`]).
//! * [`SyncService`] queues manual syncs and reads sync status and history for the API.

mod engine;
pub mod limits;
mod service;

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{Notify, watch};

use crate::persistence::{RepositoryError, SyncJobRepository};
use crate::provider_config::ProviderSettingsService;
use crate::providers::ProviderRegistry;
pub use engine::{JobOutcome, SyncEngine, SyncSettings, error_kind};
pub use service::{AccountSync, SyncError, SyncService};

/// Queues scheduled synchronizations.
pub struct SyncScheduler {
    registry: Arc<ProviderRegistry>,
    settings: Arc<ProviderSettingsService>,
    jobs: Arc<dyn SyncJobRepository>,
}

impl SyncScheduler {
    pub fn new(
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
        jobs: Arc<dyn SyncJobRepository>,
    ) -> Self {
        Self {
            registry,
            settings,
            jobs,
        }
    }

    /// Queues every active account whose provider interval has passed since its last run.
    /// Providers without an integration, disabled or not configured are skipped.
    pub async fn enqueue_due(&self, now: DateTime<Utc>) -> Result<u64, RepositoryError> {
        let mut queued = 0;
        for descriptor in self.registry.descriptors() {
            if self.registry.adapter(&descriptor.id).is_none() {
                continue;
            }
            let setup = match self.settings.setup(&descriptor.id).await {
                Ok(setup) if setup.is_usable() => setup,
                Ok(_) => continue,
                Err(error) => {
                    tracing::warn!(provider = %descriptor.id, error = %error, "could not read the provider setup");
                    continue;
                }
            };
            let interval = chrono::TimeDelta::from_std(setup.sync_interval)
                .unwrap_or(chrono::TimeDelta::hours(6));
            queued += self
                .jobs
                .enqueue_due(&descriptor.id, now - interval, now)
                .await?;
        }
        Ok(queued)
    }
}

/// How often an idle worker looks at the queue (it is also woken by manual syncs).
const WORKER_POLL: Duration = Duration::from_secs(15);
/// How often the scheduler looks for accounts to queue.
const SCHEDULER_TICK: Duration = Duration::from_secs(60);

/// Runs queued jobs until `shutdown` turns true. A shutdown stops a run between two games; the
/// job then waits in the queue.
pub async fn run_worker(
    engine: Arc<SyncEngine>,
    wake: Arc<Notify>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        if *shutdown.borrow() {
            break;
        }
        match engine.run_next(&shutdown).await {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(error) => {
                tracing::error!(error = %error, "the sync worker could not use the queue")
            }
        }
        tokio::select! {
            () = wake.notified() => {}
            () = tokio::time::sleep(WORKER_POLL) => {}
            _ = shutdown.changed() => {}
        }
    }
    tracing::info!("sync worker stopped");
}

/// Queues due synchronizations every minute until `shutdown` turns true.
pub async fn run_scheduler(
    scheduler: Arc<SyncScheduler>,
    wake: Arc<Notify>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        match scheduler.enqueue_due(Utc::now()).await {
            Ok(0) => {}
            Ok(queued) => {
                tracing::info!(queued, "scheduled synchronizations queued");
                wake.notify_one();
            }
            Err(error) => {
                tracing::error!(error = %error, "the sync scheduler could not queue jobs")
            }
        }
        tokio::select! {
            () = tokio::time::sleep(SCHEDULER_TICK) => {}
            _ = shutdown.changed() => {}
        }
        if *shutdown.borrow() {
            break;
        }
    }
    tracing::info!("sync scheduler stopped");
}

#[cfg(test)]
mod tests;
