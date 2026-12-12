//! Infrastructure layer of AchievementHub.
//!
//! Implements the ports declared in `ah-application` with concrete technology: PostgreSQL via
//! SQLx (pool, migrations, repositories), configuration from environment variables, `tracing`
//! for telemetry, AES-256-GCM credential encryption, and instance settings from the environment. Later milestones add the job queue and the shared HTTP client used by provider
//! adapters.

pub mod collections;
pub mod config;
pub mod crypto;
pub mod database;
pub mod http;
pub mod instance_settings;
pub mod passwords;
pub mod repositories;
pub mod telemetry;
