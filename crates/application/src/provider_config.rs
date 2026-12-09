//! Instance-level provider configuration.
//!
//! The effective setup of a provider combines three sources:
//! * the provider's descriptor (defaults, required instance settings);
//! * the environment (instance secrets such as `STEAM_WEB_API_KEY`), through
//!   [`InstanceSettingSource`];
//! * the database (operator overrides: enabled flag, sync interval, stricter rate limits).

use std::sync::Arc;
use std::time::Duration;

use ah_domain::ProviderId;
use ah_provider_sdk::{IntegrationStatus, ProviderDescriptor, RateLimitPolicy};
use secrecy::SecretString;

use crate::persistence::{ProviderConfigOverrides, ProviderConfigRepository, RepositoryError};
use crate::providers::ProviderRegistry;

/// Interval between scheduled syncs when the operator did not choose one.
pub const DEFAULT_SYNC_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Shortest allowed interval, to keep request volumes polite.
pub const MIN_SYNC_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// Port: values of instance settings (environment variables declared by providers).
pub trait InstanceSettingSource: Send + Sync {
    fn get(&self, key: &str) -> Option<SecretString>;
}

/// How a provider is set up on this instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSetup {
    pub provider: ProviderId,
    /// The operator has not disabled it. Unavailable providers are never enabled.
    pub enabled: bool,
    /// Every required instance setting is present.
    pub configured: bool,
    /// Names of required settings that are missing (never their values).
    pub missing_settings: Vec<String>,
    pub sync_interval: Duration,
    pub rate_limit: Option<RateLimitPolicy>,
}

impl ProviderSetup {
    /// `true` if accounts can be linked and synchronized (once an adapter exists).
    pub fn is_usable(&self) -> bool {
        self.enabled && self.configured
    }
}

/// Invalid configuration changes and lookup failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderConfigError {
    #[error("unknown provider {0}")]
    UnknownProvider(ProviderId),
    #[error("{0} is unavailable and cannot be configured")]
    Unavailable(ProviderId),
    #[error("the sync interval must be at least 15 minutes")]
    IntervalTooShort,
    #[error("a rate limit needs at least one request per window of at least one second")]
    InvalidRateLimit,
    #[error("the daily cap cannot exceed the provider's limit of {0} requests")]
    DailyCapTooHigh(u32),
    #[error("{0} is not an instance setting of this provider")]
    UndeclaredSetting(String),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// Checks operator overrides against the provider's rules. Overrides may make the provider's
/// limits stricter, never looser than a published daily cap.
pub fn validate_overrides(
    descriptor: &ProviderDescriptor,
    overrides: &ProviderConfigOverrides,
) -> Result<(), ProviderConfigError> {
    if descriptor.status == IntegrationStatus::Unavailable {
        return Err(ProviderConfigError::Unavailable(descriptor.id.clone()));
    }
    if overrides
        .sync_interval
        .is_some_and(|interval| interval < MIN_SYNC_INTERVAL)
    {
        return Err(ProviderConfigError::IntervalTooShort);
    }
    if let Some(limit) = overrides.rate_limit {
        if limit.max_requests == 0 || limit.per < Duration::from_secs(1) {
            return Err(ProviderConfigError::InvalidRateLimit);
        }
        let published_cap = descriptor.rate_limit.and_then(|policy| policy.daily_cap);
        if let Some(published) = published_cap {
            if limit.daily_cap.is_none_or(|cap| cap > published) {
                return Err(ProviderConfigError::DailyCapTooHigh(published));
            }
        }
        if limit.daily_cap == Some(0) {
            return Err(ProviderConfigError::InvalidRateLimit);
        }
    }
    Ok(())
}

/// Computes and updates provider setups.
pub struct ProviderSettingsService {
    registry: Arc<ProviderRegistry>,
    repository: Arc<dyn ProviderConfigRepository>,
    settings: Arc<dyn InstanceSettingSource>,
}

impl ProviderSettingsService {
    pub fn new(
        registry: Arc<ProviderRegistry>,
        repository: Arc<dyn ProviderConfigRepository>,
        settings: Arc<dyn InstanceSettingSource>,
    ) -> Self {
        Self {
            registry,
            repository,
            settings,
        }
    }

    fn setup_for(
        &self,
        descriptor: &ProviderDescriptor,
        overrides: Option<&ProviderConfigOverrides>,
    ) -> ProviderSetup {
        if descriptor.status == IntegrationStatus::Unavailable {
            return ProviderSetup {
                provider: descriptor.id.clone(),
                enabled: false,
                configured: false,
                missing_settings: Vec::new(),
                sync_interval: DEFAULT_SYNC_INTERVAL,
                rate_limit: None,
            };
        }
        let missing_settings: Vec<String> = descriptor
            .instance_settings
            .iter()
            .filter(|setting| setting.required && self.settings.get(&setting.key).is_none())
            .map(|setting| setting.key.clone())
            .collect();
        ProviderSetup {
            provider: descriptor.id.clone(),
            enabled: overrides.is_none_or(|overrides| overrides.enabled),
            configured: missing_settings.is_empty(),
            missing_settings,
            sync_interval: overrides
                .and_then(|overrides| overrides.sync_interval)
                .unwrap_or(DEFAULT_SYNC_INTERVAL),
            rate_limit: overrides
                .and_then(|overrides| overrides.rate_limit)
                .or(descriptor.rate_limit),
        }
    }

    fn descriptor(
        &self,
        provider: &ProviderId,
    ) -> Result<&ProviderDescriptor, ProviderConfigError> {
        self.registry
            .descriptor(provider)
            .ok_or_else(|| ProviderConfigError::UnknownProvider(provider.clone()))
    }

    /// The setup of one provider.
    pub async fn setup(&self, provider: &ProviderId) -> Result<ProviderSetup, ProviderConfigError> {
        let descriptor = self.descriptor(provider)?;
        let overrides = self.repository.get(provider).await?;
        Ok(self.setup_for(descriptor, overrides.as_ref()))
    }

    /// The setup of every registered provider, in registry order.
    pub async fn all(&self) -> Result<Vec<ProviderSetup>, ProviderConfigError> {
        let overrides = self.repository.list().await?;
        Ok(self
            .registry
            .descriptors()
            .map(|descriptor| {
                let own = overrides
                    .iter()
                    .find(|overrides| overrides.provider == descriptor.id);
                self.setup_for(descriptor, own)
            })
            .collect())
    }

    /// Validates and stores operator overrides, then returns the new setup.
    pub async fn update(
        &self,
        overrides: ProviderConfigOverrides,
    ) -> Result<ProviderSetup, ProviderConfigError> {
        let descriptor = self.descriptor(&overrides.provider)?;
        validate_overrides(descriptor, &overrides)?;
        self.repository.upsert(&overrides).await?;
        Ok(self.setup_for(descriptor, Some(&overrides)))
    }

    /// An instance secret for a provider. Only settings the provider declares can be read.
    pub fn instance_secret(
        &self,
        provider: &ProviderId,
        key: &str,
    ) -> Result<Option<SecretString>, ProviderConfigError> {
        let descriptor = self.descriptor(provider)?;
        if !descriptor
            .instance_settings
            .iter()
            .any(|setting| setting.key == key)
        {
            return Err(ProviderConfigError::UndeclaredSetting(key.to_owned()));
        }
        Ok(self.settings.get(key))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use ah_provider_sdk::{AuthMethod, Capability};
    use async_trait::async_trait;
    use secrecy::ExposeSecret;

    use super::*;

    fn id(value: &str) -> ProviderId {
        ProviderId::new(value).unwrap()
    }

    fn registry() -> Arc<ProviderRegistry> {
        let steam_like =
            ProviderDescriptor::new(id("steam"), "Steam", IntegrationStatus::Planned, "Test.")
                .with_auth_methods([AuthMethod::OpenId2])
                .with_capabilities([Capability::AchievementSchema])
                .with_rate_limit(RateLimitPolicy::per_second(1).with_daily_cap(100_000))
                .with_secret_setting("STEAM_WEB_API_KEY", "Instance key.");
        let closed = ProviderDescriptor::new(
            id("closed"),
            "Closed",
            IntegrationStatus::Unavailable,
            "Test.",
        )
        .with_unavailable_reason("No public API.");
        Arc::new(
            ProviderRegistry::builder()
                .descriptor(steam_like)
                .descriptor(closed)
                .build()
                .unwrap(),
        )
    }

    #[derive(Default)]
    struct FakeRepository(Mutex<Vec<ProviderConfigOverrides>>);

    #[async_trait]
    impl ProviderConfigRepository for FakeRepository {
        async fn get(
            &self,
            provider: &ProviderId,
        ) -> Result<Option<ProviderConfigOverrides>, RepositoryError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|o| &o.provider == provider)
                .cloned())
        }
        async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError> {
            Ok(self.0.lock().unwrap().clone())
        }
        async fn upsert(&self, overrides: &ProviderConfigOverrides) -> Result<(), RepositoryError> {
            let mut rows = self.0.lock().unwrap();
            rows.retain(|o| o.provider != overrides.provider);
            rows.push(overrides.clone());
            Ok(())
        }
    }

    struct FakeSettings(HashMap<&'static str, &'static str>);

    impl InstanceSettingSource for FakeSettings {
        fn get(&self, key: &str) -> Option<SecretString> {
            self.0
                .get(key)
                .map(|value| SecretString::from((*value).to_owned()))
        }
    }

    fn service(settings: &[(&'static str, &'static str)]) -> ProviderSettingsService {
        ProviderSettingsService::new(
            registry(),
            Arc::new(FakeRepository::default()),
            Arc::new(FakeSettings(settings.iter().copied().collect())),
        )
    }

    fn overrides() -> ProviderConfigOverrides {
        ProviderConfigOverrides {
            provider: id("steam"),
            enabled: true,
            sync_interval: None,
            rate_limit: None,
        }
    }

    #[tokio::test]
    async fn reports_missing_instance_settings_by_name() {
        let setup = service(&[]).setup(&id("steam")).await.unwrap();
        assert!(setup.enabled);
        assert!(!setup.configured);
        assert!(!setup.is_usable());
        assert_eq!(setup.missing_settings, vec!["STEAM_WEB_API_KEY"]);
        assert_eq!(setup.sync_interval, DEFAULT_SYNC_INTERVAL);
        assert_eq!(
            setup.rate_limit,
            Some(RateLimitPolicy::per_second(1).with_daily_cap(100_000))
        );
    }

    #[tokio::test]
    async fn configured_providers_are_usable_and_overrides_apply() {
        let service = service(&[("STEAM_WEB_API_KEY", "secret")]);
        let setup = service
            .update(ProviderConfigOverrides {
                enabled: false,
                sync_interval: Some(Duration::from_secs(3600)),
                rate_limit: Some(RateLimitPolicy::per_second(1).with_daily_cap(50_000)),
                ..overrides()
            })
            .await
            .unwrap();
        assert!(setup.configured);
        assert!(!setup.enabled, "disabled by the operator");
        assert_eq!(setup.sync_interval, Duration::from_secs(3600));

        let all = service.all().await.unwrap();
        assert_eq!(all[0], setup);
        assert!(!all[1].enabled, "unavailable providers are never enabled");
    }

    #[tokio::test]
    async fn rejects_overrides_that_break_the_rules() {
        let service = service(&[]);
        let too_frequent = ProviderConfigOverrides {
            sync_interval: Some(Duration::from_secs(60)),
            ..overrides()
        };
        assert_eq!(
            service.update(too_frequent).await,
            Err(ProviderConfigError::IntervalTooShort)
        );

        let above_terms = ProviderConfigOverrides {
            rate_limit: Some(RateLimitPolicy::per_second(5).with_daily_cap(200_000)),
            ..overrides()
        };
        assert_eq!(
            service.update(above_terms).await,
            Err(ProviderConfigError::DailyCapTooHigh(100_000))
        );

        let without_cap = ProviderConfigOverrides {
            rate_limit: Some(RateLimitPolicy::per_second(5)),
            ..overrides()
        };
        assert_eq!(
            service.update(without_cap).await,
            Err(ProviderConfigError::DailyCapTooHigh(100_000))
        );

        let closed = ProviderConfigOverrides {
            provider: id("closed"),
            ..overrides()
        };
        assert_eq!(
            service.update(closed).await,
            Err(ProviderConfigError::Unavailable(id("closed")))
        );
    }

    #[tokio::test]
    async fn only_declared_secrets_can_be_read() {
        let service = service(&[
            ("STEAM_WEB_API_KEY", "secret"),
            ("DATABASE_URL", "postgres://"),
        ]);
        let secret = service
            .instance_secret(&id("steam"), "STEAM_WEB_API_KEY")
            .unwrap()
            .unwrap();
        assert_eq!(secret.expose_secret(), "secret");
        assert_eq!(
            service
                .instance_secret(&id("steam"), "DATABASE_URL")
                .unwrap_err(),
            ProviderConfigError::UndeclaredSetting("DATABASE_URL".into())
        );
    }
}
