//! System status: liveness and readiness of AchievementHub and its dependencies.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

/// Port: a dependency whose availability determines whether the service is ready
/// (the database today; the job queue and provider health later).
#[async_trait]
pub trait HealthProbe: Send + Sync {
    /// Short, stable name shown in readiness reports (for example `database`).
    fn name(&self) -> &'static str;

    /// Checks the dependency. Implementations must return a sanitized message that is safe to
    /// expose publicly and log the detailed cause themselves.
    async fn check(&self) -> Result<(), ProbeError>;
}

/// A sanitized, publicly safe description of why a probe failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProbeError(String);

impl ProbeError {
    /// Creates a probe error. The message must not contain secrets, hostnames or credentials.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Status of one component or of the whole system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentStatus {
    Up,
    Down,
}

/// Result of one probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentCheck {
    pub name: &'static str,
    pub status: ComponentStatus,
    pub latency: Duration,
    pub error: Option<String>,
}

/// Aggregated readiness of the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readiness {
    pub status: ComponentStatus,
    pub checks: Vec<ComponentCheck>,
}

impl Readiness {
    /// `true` when every probe reported [`ComponentStatus::Up`].
    pub fn is_ready(&self) -> bool {
        self.status == ComponentStatus::Up
    }
}

/// Use case: report whether the system and its dependencies are available.
pub struct SystemStatusService {
    probes: Vec<Arc<dyn HealthProbe>>,
    probe_timeout: Duration,
}

impl SystemStatusService {
    /// Creates the service. Each probe gets at most `probe_timeout` before it counts as down.
    pub fn new(probes: Vec<Arc<dyn HealthProbe>>, probe_timeout: Duration) -> Self {
        Self {
            probes,
            probe_timeout,
        }
    }

    /// Runs every probe and aggregates the results. The system is ready only if all probes pass.
    pub async fn readiness(&self) -> Readiness {
        let mut checks = Vec::with_capacity(self.probes.len());

        for probe in &self.probes {
            let started = Instant::now();
            let outcome = tokio::time::timeout(self.probe_timeout, probe.check()).await;
            let latency = started.elapsed();

            let (status, error) = match outcome {
                Ok(Ok(())) => (ComponentStatus::Up, None),
                Ok(Err(err)) => (ComponentStatus::Down, Some(err.to_string())),
                Err(_elapsed) => (
                    ComponentStatus::Down,
                    Some(format!(
                        "timed out after {} ms",
                        self.probe_timeout.as_millis()
                    )),
                ),
            };

            checks.push(ComponentCheck {
                name: probe.name(),
                status,
                latency,
                error,
            });
        }

        let status = if checks
            .iter()
            .all(|check| check.status == ComponentStatus::Up)
        {
            ComponentStatus::Up
        } else {
            ComponentStatus::Down
        };

        Readiness { status, checks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedProbe {
        name: &'static str,
        result: Result<(), ProbeError>,
    }

    #[async_trait]
    impl HealthProbe for FixedProbe {
        fn name(&self) -> &'static str {
            self.name
        }

        async fn check(&self) -> Result<(), ProbeError> {
            self.result.clone()
        }
    }

    struct SlowProbe;

    #[async_trait]
    impl HealthProbe for SlowProbe {
        fn name(&self) -> &'static str {
            "slow"
        }

        async fn check(&self) -> Result<(), ProbeError> {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(())
        }
    }

    fn service(probes: Vec<Arc<dyn HealthProbe>>) -> SystemStatusService {
        SystemStatusService::new(probes, Duration::from_millis(50))
    }

    #[tokio::test]
    async fn ready_without_probes() {
        let readiness = service(Vec::new()).readiness().await;
        assert!(readiness.is_ready());
        assert!(readiness.checks.is_empty());
    }

    #[tokio::test]
    async fn ready_when_all_probes_pass() {
        let readiness = service(vec![Arc::new(FixedProbe {
            name: "database",
            result: Ok(()),
        })])
        .readiness()
        .await;

        assert!(readiness.is_ready());
        assert_eq!(readiness.checks.len(), 1);
        assert_eq!(readiness.checks[0].name, "database");
        assert_eq!(readiness.checks[0].status, ComponentStatus::Up);
        assert_eq!(readiness.checks[0].error, None);
    }

    #[tokio::test]
    async fn not_ready_when_any_probe_fails() {
        let readiness = service(vec![
            Arc::new(FixedProbe {
                name: "database",
                result: Ok(()),
            }),
            Arc::new(FixedProbe {
                name: "queue",
                result: Err(ProbeError::new("queue unreachable")),
            }),
        ])
        .readiness()
        .await;

        assert!(!readiness.is_ready());
        assert_eq!(readiness.checks[1].status, ComponentStatus::Down);
        assert_eq!(
            readiness.checks[1].error.as_deref(),
            Some("queue unreachable")
        );
    }

    #[tokio::test]
    async fn slow_probes_time_out_instead_of_blocking() {
        let readiness = service(vec![Arc::new(SlowProbe)]).readiness().await;

        assert!(!readiness.is_ready());
        assert_eq!(
            readiness.checks[0].error.as_deref(),
            Some("timed out after 50 ms")
        );
        assert!(readiness.checks[0].latency < Duration::from_secs(5));
    }
}
