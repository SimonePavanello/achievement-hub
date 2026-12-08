//! Application layer of AchievementHub.
//!
//! Use cases live here, together with the **ports** (traits) they need from the outside world:
//! repositories, provider adapters, clocks, credential vaults, job queues. This crate never
//! depends on SQLx, Axum or HTTP clients; the infrastructure layer implements the ports and the
//! API crate wires everything together.
//!
//! Milestone 1 contains the system-status use case and its [`system::HealthProbe`] port.

pub mod system;

/// Re-export of the domain crate, so callers can depend on a single application crate.
pub use ah_domain as domain;
