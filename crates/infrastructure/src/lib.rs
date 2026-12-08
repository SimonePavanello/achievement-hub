//! Infrastructure layer of AchievementHub.
//!
//! Implements the ports declared in `ah-application` with concrete technology: PostgreSQL via
//! SQLx, configuration from environment variables, and `tracing` for telemetry. Later milestones
//! add repositories, credential encryption, the job queue and the shared HTTP client used by
//! provider adapters.

pub mod config;
pub mod database;
pub mod telemetry;
