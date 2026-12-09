//! Infrastructure layer of AchievementHub.
//!
//! Implements the ports declared in `ah-application` with concrete technology: PostgreSQL via
//! SQLx (pool, migrations, repositories), configuration from environment variables, and
//! `tracing` for telemetry. Later milestones add credential encryption, the job queue and the
//! shared HTTP client used by provider adapters.

pub mod config;
pub mod database;
pub mod repositories;
pub mod telemetry;
