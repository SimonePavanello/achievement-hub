//! Built-in provider catalog, registered by the composition root at startup.
//!
//! The descriptors mirror `docs/PROVIDER_INTEGRATION.md`: keep both in sync. Providers with an
//! adapter crate (Steam since Milestone 3, RetroAchievements since Milestone 4) bring their own
//! descriptor and are registered with `ProviderRegistryBuilder::adapter`; the others are
//! described here.

use ah_application::domain::ProviderId;
use ah_application::provider_sdk::GamingProvider;
use ah_application::provider_sdk::{IntegrationStatus, ProviderDescriptor};
use ah_application::providers::{ProviderRegistry, RegistryError};
use std::sync::Arc;

fn id(value: &'static str) -> ProviderId {
    ProviderId::new(value).expect("built-in provider IDs are valid")
}

fn unavailable(
    provider: &'static str,
    name: &'static str,
    summary: &'static str,
    reason: &'static str,
) -> ProviderDescriptor {
    ProviderDescriptor::new(id(provider), name, IntegrationStatus::Unavailable, summary)
        .with_unavailable_reason(reason)
}

/// Every provider known to AchievementHub, in display order.
pub fn provider_registry(
    steam: Arc<dyn GamingProvider>,
    retroachievements: Arc<dyn GamingProvider>,
) -> Result<ProviderRegistry, RegistryError> {
    ProviderRegistry::builder()
        .adapter(steam)
        .adapter(retroachievements)
        .descriptor(
            unavailable(
                "playstation",
                "PlayStation Network",
                "Trophies earned on PlayStation consoles.",
                "Sony offers no public trophy API. Community tools rely on undocumented endpoints \
                 and a browser session token, which AchievementHub will not collect.",
            )
            .with_roadmap("Re-evaluated in Milestone 7"),
        )
        .descriptor(
            unavailable(
                "xbox",
                "Xbox Network",
                "Achievements and Gamerscore from Xbox consoles and Windows.",
                "Microsoft documents Xbox sign-in for websites of Xbox games. Whether a \
                 third-party app may use it is unconfirmed.",
            )
            .with_documentation_url(
                "https://learn.microsoft.com/en-us/gaming/gdk/docs/services/fundamentals/s2s-auth-calls/service-authentication/live-website-authentication",
            )
            .with_roadmap("Feasibility review in Milestone 7"),
        )
        .descriptor(
            unavailable(
                "gog",
                "GOG",
                "Achievements from GOG Galaxy.",
                "GOG has no official public API for player achievements.",
            )
            .with_roadmap("Analysis in Milestone 7"),
        )
        .descriptor(
            unavailable(
                "epic-games",
                "Epic Games",
                "Achievements from the Epic Games Store.",
                "Epic Online Services achievements are limited to each developer's own game. \
                 There is no API for a player's achievements across the store.",
            )
            .with_roadmap("Analysis in Milestone 7"),
        )
        .descriptor(unavailable(
            "ubisoft-connect",
            "Ubisoft Connect",
            "Achievements from Ubisoft Connect.",
            "Ubisoft offers no public API for player achievements.",
        ))
        .descriptor(unavailable(
            "ea-app",
            "EA app",
            "Achievements from the EA app.",
            "EA offers no public API for player achievements.",
        ))
        .descriptor(unavailable(
            "nintendo",
            "Nintendo",
            "Nintendo consoles.",
            "Nintendo platforms have no achievement system and no public API.",
        ))
        .build()
}

#[cfg(test)]
mod tests {
    use ah_provider_retroachievements::{RetroAchievementsConfig, RetroAchievementsProvider};
    use ah_provider_steam::{SteamConfig, SteamProvider};

    use super::*;

    fn registry() -> ProviderRegistry {
        let http = reqwest::Client::new();
        let steam = SteamProvider::new(http.clone(), SteamConfig::new(None));
        let retroachievements =
            RetroAchievementsProvider::new(http, RetroAchievementsConfig::new(None));
        provider_registry(Arc::new(steam), Arc::new(retroachievements)).expect("catalog builds")
    }

    #[test]
    fn the_catalog_is_valid() {
        assert_eq!(registry().len(), 9);
    }

    #[test]
    fn only_verified_integrations_are_available() {
        // Update together with docs/PROVIDER_INTEGRATION.md when an adapter is verified against
        // the live API (Steam: Milestone 3).
        let available: Vec<_> = registry()
            .descriptors()
            .filter(|d| d.status == IntegrationStatus::Available)
            .map(|d| d.id.to_string())
            .collect();
        assert_eq!(available, ["steam"]);
    }

    #[test]
    fn scores_stay_namespaced_per_provider() {
        for descriptor in registry().descriptors() {
            for metric in &descriptor.metrics {
                assert_eq!(metric.kind.provider(), &descriptor.id);
            }
        }
    }
}
