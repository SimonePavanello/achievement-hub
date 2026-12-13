//! Provider registry: every known provider, with an adapter only where an integration exists.
//!
//! The registry is built once at startup by the composition root. It refuses invalid
//! descriptors, duplicate IDs, "available" providers without an adapter, and adapters for
//! providers that are only planned or unavailable. These rules keep the UI honest: a provider is
//! shown as connectable only when there is real code behind it.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use ah_domain::{FieldSupport, ProviderId};
use ah_provider_sdk::{Capability, GamingProvider, IntegrationStatus, ProviderDescriptor};

/// Which optional fields the provider supplies, derived from its declared capabilities. Used to
/// turn stored `NULL`s back into `Unavailable` or `Unsupported`.
pub fn field_support(descriptor: &ProviderDescriptor) -> FieldSupport {
    FieldSupport {
        hidden_achievements: descriptor.supports(Capability::HiddenAchievements),
        achievement_points: descriptor.supports(Capability::AchievementPoints),
        trophy_grades: descriptor.supports(Capability::TrophyGrades),
        global_rarity: descriptor.supports(Capability::GlobalRarity),
        unlock_timestamps: descriptor.supports(Capability::UnlockTimestamps),
        hardcore_mode: descriptor.supports(Capability::HardcoreMode),
        playtime: descriptor.supports(Capability::Playtime),
        completion_awards: descriptor.supports(Capability::CompletionAwards),
    }
}

/// Why the registry could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("provider {0} is registered more than once")]
    Duplicate(ProviderId),
    #[error("provider {id} has an invalid descriptor: {details}")]
    InvalidDescriptor { id: ProviderId, details: String },
    #[error("provider {0} is marked available but has no adapter")]
    AvailableWithoutAdapter(ProviderId),
    #[error("provider {id} has an adapter but its status is {status:?}")]
    AdapterNotAllowed {
        id: ProviderId,
        status: IntegrationStatus,
    },
}

struct Entry {
    descriptor: ProviderDescriptor,
    adapter: Option<Arc<dyn GamingProvider>>,
}

/// All providers known to this instance, in registration order.
pub struct ProviderRegistry {
    entries: Vec<Entry>,
    index: HashMap<ProviderId, usize>,
}

impl ProviderRegistry {
    /// Starts building a registry.
    pub fn builder() -> ProviderRegistryBuilder {
        ProviderRegistryBuilder::default()
    }

    /// Every descriptor, in registration order.
    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.entries.iter().map(|entry| &entry.descriptor)
    }

    /// The descriptor of one provider.
    pub fn descriptor(&self, id: &ProviderId) -> Option<&ProviderDescriptor> {
        self.index
            .get(id)
            .map(|&position| &self.entries[position].descriptor)
    }

    /// The adapter of one provider, if an integration exists.
    pub fn adapter(&self, id: &ProviderId) -> Option<Arc<dyn GamingProvider>> {
        self.index
            .get(id)
            .and_then(|&position| self.entries[position].adapter.clone())
    }

    /// Number of registered providers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` if no provider is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.entries.iter().map(|entry| {
                (
                    entry.descriptor.id.as_str(),
                    entry.descriptor.status,
                    entry.adapter.is_some(),
                )
            }))
            .finish()
    }
}

/// Collects descriptors and adapters, then validates them all at once.
#[derive(Default)]
pub struct ProviderRegistryBuilder {
    entries: Vec<Entry>,
}

impl ProviderRegistryBuilder {
    /// Registers a provider that has no adapter (planned or unavailable integrations).
    pub fn descriptor(mut self, descriptor: ProviderDescriptor) -> Self {
        self.entries.push(Entry {
            descriptor,
            adapter: None,
        });
        self
    }

    /// Registers an implemented provider. Its descriptor comes from the adapter itself.
    pub fn adapter(mut self, adapter: Arc<dyn GamingProvider>) -> Self {
        self.entries.push(Entry {
            descriptor: adapter.descriptor().clone(),
            adapter: Some(adapter),
        });
        self
    }

    /// Validates every entry and builds the registry.
    pub fn build(self) -> Result<ProviderRegistry, RegistryError> {
        let mut index = HashMap::with_capacity(self.entries.len());

        for (position, entry) in self.entries.iter().enumerate() {
            let descriptor = &entry.descriptor;
            let id = descriptor.id.clone();

            if let Err(violations) = descriptor.validate() {
                return Err(RegistryError::InvalidDescriptor {
                    id,
                    details: violations
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; "),
                });
            }

            match (descriptor.status, entry.adapter.is_some()) {
                (IntegrationStatus::Available, false) => {
                    return Err(RegistryError::AvailableWithoutAdapter(id));
                }
                (status @ (IntegrationStatus::Planned | IntegrationStatus::Unavailable), true) => {
                    return Err(RegistryError::AdapterNotAllowed { id, status });
                }
                _ => {}
            }

            if index.insert(id.clone(), position).is_some() {
                return Err(RegistryError::Duplicate(id));
            }
        }

        Ok(ProviderRegistry {
            entries: self.entries,
            index,
        })
    }
}

#[cfg(test)]
mod tests {
    use ah_provider_sdk::model::{
        AccountContext, GameAchievementsSnapshot, LinkChallenge, LinkRequest, LinkResponse,
        LinkedAccount, ProviderGameRef, ProviderGameSummary, ProviderHealth, ProviderProfile,
    };
    use ah_provider_sdk::{AuthMethod, Capability, ProviderError};
    use async_trait::async_trait;

    use super::*;

    fn id(value: &str) -> ProviderId {
        ProviderId::new(value).unwrap()
    }

    fn integrated(value: &str, status: IntegrationStatus) -> ProviderDescriptor {
        ProviderDescriptor::new(id(value), value, status, "Test provider.")
            .with_auth_methods([AuthMethod::OAuth2])
            .with_capabilities([Capability::AchievementSchema])
    }

    fn unavailable(value: &str) -> ProviderDescriptor {
        ProviderDescriptor::new(id(value), value, IntegrationStatus::Unavailable, "Closed.")
            .with_unavailable_reason("No public API.")
    }

    /// Test-only adapter. Registry tests never call it.
    struct FakeAdapter(ProviderDescriptor);

    #[async_trait]
    impl GamingProvider for FakeAdapter {
        fn descriptor(&self) -> &ProviderDescriptor {
            &self.0
        }
        async fn health_check(&self) -> ProviderHealth {
            unimplemented!("not called by registry tests")
        }
        async fn begin_link(&self, _: LinkRequest) -> Result<LinkChallenge, ProviderError> {
            unimplemented!("not called by registry tests")
        }
        async fn complete_link(&self, _: LinkResponse) -> Result<LinkedAccount, ProviderError> {
            unimplemented!("not called by registry tests")
        }
        async fn fetch_profile(
            &self,
            _: &AccountContext,
        ) -> Result<ProviderProfile, ProviderError> {
            unimplemented!("not called by registry tests")
        }
        async fn fetch_library(
            &self,
            _: &AccountContext,
        ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
            unimplemented!("not called by registry tests")
        }
        async fn fetch_game_achievements(
            &self,
            _: &AccountContext,
            _: &ProviderGameRef,
        ) -> Result<GameAchievementsSnapshot, ProviderError> {
            unimplemented!("not called by registry tests")
        }
    }

    fn adapter(descriptor: ProviderDescriptor) -> Arc<dyn GamingProvider> {
        Arc::new(FakeAdapter(descriptor))
    }

    #[test]
    fn keeps_registration_order_and_finds_providers() {
        let registry = ProviderRegistry::builder()
            .adapter(adapter(integrated("alpha", IntegrationStatus::Available)))
            .descriptor(integrated("beta", IntegrationStatus::Planned))
            .descriptor(unavailable("gamma"))
            .build()
            .unwrap();

        let ids: Vec<_> = registry.descriptors().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["alpha", "beta", "gamma"]);
        assert_eq!(registry.len(), 3);
        assert!(registry.adapter(&id("alpha")).is_some());
        assert!(registry.adapter(&id("beta")).is_none());
        assert_eq!(
            registry.descriptor(&id("gamma")).unwrap().status,
            IntegrationStatus::Unavailable
        );
        assert!(registry.descriptor(&id("delta")).is_none());
    }

    #[test]
    fn rejects_duplicates() {
        let result = ProviderRegistry::builder()
            .descriptor(unavailable("alpha"))
            .descriptor(unavailable("alpha"))
            .build();
        assert_eq!(result.unwrap_err(), RegistryError::Duplicate(id("alpha")));
    }

    #[test]
    fn available_requires_an_adapter() {
        let result = ProviderRegistry::builder()
            .descriptor(integrated("alpha", IntegrationStatus::Available))
            .build();
        assert_eq!(
            result.unwrap_err(),
            RegistryError::AvailableWithoutAdapter(id("alpha"))
        );
    }

    #[test]
    fn planned_and_unavailable_providers_cannot_have_adapters() {
        let result = ProviderRegistry::builder()
            .adapter(adapter(integrated("alpha", IntegrationStatus::Planned)))
            .build();
        assert!(matches!(
            result.unwrap_err(),
            RegistryError::AdapterNotAllowed {
                status: IntegrationStatus::Planned,
                ..
            }
        ));
    }

    #[test]
    fn rejects_invalid_descriptors_with_details() {
        let missing_reason = ProviderDescriptor::new(
            id("alpha"),
            "Alpha",
            IntegrationStatus::Unavailable,
            "Closed.",
        );
        let error = ProviderRegistry::builder()
            .descriptor(missing_reason)
            .build()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("descriptor.unavailable_reason_required"),
            "{error}"
        );
    }
}
