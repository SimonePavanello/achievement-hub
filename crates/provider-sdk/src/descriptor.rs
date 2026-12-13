//! Static description of a provider, available even when it is disabled, down or unavailable.

use std::time::Duration;

use ah_domain::{ProviderId, ScoreKind};
use serde::{Deserialize, Serialize};

use crate::capability::{Capability, CapabilitySet};
use crate::contract::ContractViolation;
use crate::model::LinkField;

/// How far an integration is. Only `Available` may be presented as "supported".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationStatus {
    /// Implemented and verified against the live API.
    Available,
    /// Being implemented; not yet verified.
    InDevelopment,
    /// Feasible and scheduled; no adapter yet.
    Planned,
    /// No legitimate, documented integration exists today. Never has an adapter.
    Unavailable,
}

/// How a user links an account on the provider. Gaming passwords are never one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuthMethod {
    /// Sign-in through the provider with OpenID 2.0 (for example Steam). No secret is stored.
    #[serde(rename = "openid2")]
    OpenId2,
    /// OAuth 2.0 authorization; refresh tokens are stored encrypted.
    #[serde(rename = "oauth2")]
    OAuth2,
    /// An API key that the provider issues to the user for this purpose.
    #[serde(rename = "api_key")]
    ProviderApiKey,
    /// A public username or profile. Reads public data only and does not prove ownership.
    #[serde(rename = "public_profile")]
    PublicProfile,
}

/// A provider-specific score, such as RetroAchievements points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricDescriptor {
    /// The metric identifier, namespaced by the provider.
    pub kind: ScoreKind,
    /// Human-readable name, for example "RetroPoints".
    pub label: String,
}

/// A setting the operator of an instance provides for this provider, through an environment
/// variable (for example the instance's Steam Web API key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceSetting {
    /// Environment variable name, for example `STEAM_WEB_API_KEY`.
    pub key: String,
    /// What the setting is and where to get it.
    pub description: String,
    /// Secret values are never logged, echoed or sent to the browser.
    pub secret: bool,
    /// Without required settings the provider cannot work on this instance.
    pub required: bool,
}

/// Outbound request budget for one provider. The sync engine enforces it; adapters do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitPolicy {
    /// Requests allowed per `per` window (token bucket size).
    pub max_requests: u32,
    /// Length of the window.
    pub per: Duration,
    /// Hard daily cap from the provider's terms, if any.
    pub daily_cap: Option<u32>,
}

impl RateLimitPolicy {
    /// `max_requests` per second, without a daily cap.
    pub const fn per_second(max_requests: u32) -> Self {
        Self {
            max_requests,
            per: Duration::from_secs(1),
            daily_cap: None,
        }
    }

    /// Adds a daily cap.
    pub const fn with_daily_cap(mut self, daily_cap: u32) -> Self {
        self.daily_cap = Some(daily_cap);
        self
    }
}

/// Everything the core knows about a provider without calling it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderDescriptor {
    pub id: ProviderId,
    pub display_name: String,
    pub status: IntegrationStatus,
    /// One or two sentences on what the integration uses or why it is not possible.
    pub summary: String,
    /// Required when `status` is `Unavailable`: why no integration exists.
    pub unavailable_reason: Option<String>,
    pub auth_methods: Vec<AuthMethod>,
    pub capabilities: CapabilitySet,
    pub metrics: Vec<MetricDescriptor>,
    pub rate_limit: Option<RateLimitPolicy>,
    pub documentation_url: Option<String>,
    pub terms_url: Option<String>,
    /// Where the integration stands on the roadmap, for example "Milestone 3".
    pub roadmap: Option<String>,
    /// Settings the operator of an instance must or may provide.
    pub instance_settings: Vec<InstanceSetting>,
    /// What the user fills in to link an account, for providers linked with a form (a public
    /// username, an optional own API key). Empty for providers that redirect to a sign-in page.
    pub link_form: Vec<LinkField>,
}

impl ProviderDescriptor {
    /// Starts a descriptor with no auth methods, capabilities or metrics.
    pub fn new(
        id: ProviderId,
        display_name: impl Into<String>,
        status: IntegrationStatus,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            id,
            display_name: display_name.into(),
            status,
            summary: summary.into(),
            unavailable_reason: None,
            auth_methods: Vec::new(),
            capabilities: CapabilitySet::new(),
            metrics: Vec::new(),
            rate_limit: None,
            documentation_url: None,
            terms_url: None,
            roadmap: None,
            instance_settings: Vec::new(),
            link_form: Vec::new(),
        }
    }

    pub fn with_unavailable_reason(mut self, reason: impl Into<String>) -> Self {
        self.unavailable_reason = Some(reason.into());
        self
    }

    pub fn with_auth_methods(mut self, methods: impl IntoIterator<Item = AuthMethod>) -> Self {
        self.auth_methods = methods.into_iter().collect();
        self
    }

    pub fn with_capabilities(mut self, capabilities: impl Into<CapabilitySet>) -> Self {
        self.capabilities = capabilities.into();
        self
    }

    pub fn with_metric(mut self, kind: ScoreKind, label: impl Into<String>) -> Self {
        self.metrics.push(MetricDescriptor {
            kind,
            label: label.into(),
        });
        self
    }

    pub fn with_rate_limit(mut self, policy: RateLimitPolicy) -> Self {
        self.rate_limit = Some(policy);
        self
    }

    pub fn with_documentation_url(mut self, url: impl Into<String>) -> Self {
        self.documentation_url = Some(url.into());
        self
    }

    pub fn with_terms_url(mut self, url: impl Into<String>) -> Self {
        self.terms_url = Some(url.into());
        self
    }

    pub fn with_roadmap(mut self, roadmap: impl Into<String>) -> Self {
        self.roadmap = Some(roadmap.into());
        self
    }

    /// Declares a required, secret instance setting such as an API key.
    pub fn with_secret_setting(
        mut self,
        key: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        self.instance_settings.push(InstanceSetting {
            key: key.into(),
            description: description.into(),
            secret: true,
            required: true,
        });
        self
    }

    /// Adds an input to the link form.
    pub fn with_link_field(mut self, field: LinkField) -> Self {
        self.link_form.push(field);
        self
    }

    /// `true` if accounts are linked by sending the user to the provider's sign-in page.
    pub fn links_by_redirect(&self) -> bool {
        self.auth_methods
            .iter()
            .any(|method| matches!(method, AuthMethod::OpenId2 | AuthMethod::OAuth2))
    }

    /// `true` if the provider declares `capability`.
    pub fn supports(&self, capability: Capability) -> bool {
        self.capabilities.contains(capability)
    }

    /// Checks the descriptor's invariants. The registry refuses invalid descriptors.
    pub fn validate(&self) -> Result<(), Vec<ContractViolation>> {
        let violations = crate::contract::check_descriptor(self);
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> ProviderId {
        ProviderId::new(value).unwrap()
    }

    #[test]
    fn auth_methods_use_stable_names() {
        let json = serde_json::to_string(&[
            AuthMethod::OpenId2,
            AuthMethod::OAuth2,
            AuthMethod::ProviderApiKey,
            AuthMethod::PublicProfile,
        ])
        .unwrap();
        assert_eq!(json, r#"["openid2","oauth2","api_key","public_profile"]"#);
    }

    #[test]
    fn statuses_use_snake_case() {
        assert_eq!(
            serde_json::to_string(&IntegrationStatus::InDevelopment).unwrap(),
            "\"in_development\""
        );
    }

    #[test]
    fn builder_sets_every_field() {
        let descriptor = ProviderDescriptor::new(
            id("steam"),
            "Steam",
            IntegrationStatus::Planned,
            "Official Steam Web API.",
        )
        .with_auth_methods([AuthMethod::OpenId2])
        .with_capabilities([
            Capability::Profile,
            Capability::Library,
            Capability::AchievementSchema,
        ])
        .with_rate_limit(RateLimitPolicy::per_second(1).with_daily_cap(100_000))
        .with_documentation_url("https://partner.steamgames.com/doc/webapi_overview")
        .with_roadmap("Milestone 3");

        assert!(descriptor.supports(Capability::Library));
        assert!(!descriptor.supports(Capability::HardcoreMode));
        assert_eq!(descriptor.rate_limit.unwrap().daily_cap, Some(100_000));
        assert_eq!(descriptor.validate(), Ok(()));
    }
}
