//! Provider-independent domain model of AchievementHub.
//!
//! This crate is pure: no I/O, no async runtime, no HTTP or database types. Everything that is
//! specific to Steam, RetroAchievements or any other service lives in provider adapters and is
//! translated into these types at the boundary.
//!
//! Milestone 1 provides the foundational primitives the rest of the model builds on:
//!
//! * [`Field`]: explicit availability semantics for provider-sourced data
//!   (available / unavailable / unsupported / not synced).
//! * [`ProviderId`]: the stable identifier of a gaming provider.
//! * [`ScoreKind`], [`Score`], [`ScoreTotals`]: provider-specific metrics that can never be
//!   summed across kinds.

pub mod field;
pub mod provider;
pub mod score;

mod slug;

pub use field::Field;
pub use provider::{InvalidProviderId, ProviderId};
pub use score::{InvalidScoreKind, Score, ScoreError, ScoreKind, ScoreTotals};
