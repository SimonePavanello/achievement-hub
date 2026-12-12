//! Provider SDK of AchievementHub.
//!
//! Every gaming provider (Steam, RetroAchievements, …) is an adapter that implements
//! [`GamingProvider`] and describes itself with a [`ProviderDescriptor`]. Adapters depend only on
//! this crate and on `ah-domain`: they never see the database, the HTTP API or other providers.
//!
//! * [`descriptor`]: static metadata (integration status, authentication, capabilities, metrics,
//!   rate limits). Providers that cannot be integrated legitimately get a descriptor with
//!   [`IntegrationStatus::Unavailable`] and **no adapter**.
//! * [`capability`]: what a provider can supply. The core checks capabilities before calling an
//!   adapter, and fields of unsupported capabilities are `Field::Unsupported`.
//! * [`model`]: the data adapters return. Optional values are `Field<T>`, so missing data always
//!   carries a reason.
//! * [`error`]: classified errors that let the sync engine retry, back off or ask the user to
//!   act, without knowing the provider.
//! * [`contract`]: invariants every descriptor and every adapter response must satisfy. Adapter
//!   tests run these checks.
//!
//! See `docs/PROVIDER_INTEGRATION.md` for the integration policy and the per-provider analysis.

pub mod budget;
pub mod capability;
pub mod contract;
pub mod descriptor;
pub mod error;
pub mod model;
pub mod provider;

pub use budget::{RequestBudget, Unlimited};
pub use capability::{Capability, CapabilitySet};
pub use contract::ContractViolation;
pub use descriptor::{
    AuthMethod, InstanceSetting, IntegrationStatus, MetricDescriptor, ProviderDescriptor,
    RateLimitPolicy,
};
pub use error::ProviderError;
pub use provider::GamingProvider;
