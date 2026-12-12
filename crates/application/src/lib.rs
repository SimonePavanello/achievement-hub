//! Application layer of AchievementHub.
//!
//! Use cases live here, together with the **ports** (traits) they need from the outside world:
//! repositories, provider adapters, clocks, credential vaults, job queues. This crate never
//! depends on SQLx, Axum or HTTP clients; the infrastructure layer implements the ports and the
//! API crate wires everything together.
//!
//! Modules:
//!
//! * [`system`]: system status (liveness and readiness) and its [`system::HealthProbe`] port.
//! * [`providers`]: the provider registry.
//! * [`persistence`]: repository ports (users, gaming accounts, progress, sync history).
//! * [`progress`]: storing synchronized game snapshots and reading library and achievements.
//! * [`provider_config`]: instance-level provider setup (settings, overrides, rate limits).
//! * [`secrets`]: encryption port and the vault for gaming-account credentials.
//! * [`sync`]: the synchronization queue, engine, scheduler and the "sync now" service.
//! * [`auth`]: AchievementHub accounts, sessions, password policy; [`rate_limit`] slows down
//!   password guessing.
//! * [`accounts`]: listing and unlinking a user's gaming accounts; [`linking`] links them
//!   through the provider's own sign-in.

pub mod accounts;
pub mod auth;
pub mod collections;
pub mod linking;
pub mod persistence;
pub mod progress;
pub mod provider_config;
pub mod providers;
pub mod rate_limit;
pub mod secrets;
pub mod sync;
pub mod system;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

/// Re-exports, so callers can depend on a single application crate.
pub use ah_domain as domain;
pub use ah_provider_sdk as provider_sdk;
