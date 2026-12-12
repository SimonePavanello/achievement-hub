//! PostgreSQL implementations of the persistence ports in `ah_application::persistence`.
//!
//! Queries use SQLx at runtime (no compile-time database). The integration tests in
//! `tests/repositories.rs` run every query against a real PostgreSQL database.

mod accounts;
mod audit;
mod link_attempts;
mod progress;
mod provider_config;
mod sessions;
mod sync_jobs;
mod sync_runs;
mod users;

pub use accounts::PgGamingAccountRepository;
pub use audit::PgAuditLog;
pub use link_attempts::PgLinkAttemptRepository;
pub use progress::PgProgressRepository;
pub use provider_config::PgProviderConfigRepository;
pub use sessions::PgSessionRepository;
pub use sync_jobs::PgSyncJobRepository;
pub use sync_runs::PgSyncRunRepository;
pub use users::PgUserRepository;

use ah_application::persistence::RepositoryError;

/// Maps SQLx errors to the storage-independent error type. Database details are logged, not
/// returned, so messages stay safe to show.
pub(crate) fn map_error(error: sqlx::Error) -> RepositoryError {
    match &error {
        sqlx::Error::RowNotFound => RepositoryError::NotFound,
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            RepositoryError::Conflict(database.constraint().unwrap_or("unique").to_owned())
        }
        sqlx::Error::Database(database)
            if database.is_check_violation() || database.is_foreign_key_violation() =>
        {
            RepositoryError::Invalid(database.constraint().unwrap_or("constraint").to_owned())
        }
        sqlx::Error::ColumnDecode { .. }
        | sqlx::Error::ColumnNotFound(_)
        | sqlx::Error::Decode(_)
        | sqlx::Error::TypeNotFound { .. } => RepositoryError::Corrupt(error.to_string()),
        _ => {
            tracing::warn!(error = %error, "database operation failed");
            RepositoryError::Unavailable("database operation failed".to_owned())
        }
    }
}

/// A stored value that cannot be turned back into the domain.
pub(crate) fn corrupt(column: &str, error: impl std::fmt::Display) -> RepositoryError {
    RepositoryError::Corrupt(format!("{column}: {error}"))
}

/// Converts a counter read from the database (never negative by constraint).
pub(crate) fn to_u32(column: &str, value: i64) -> Result<u32, RepositoryError> {
    u32::try_from(value).map_err(|error| corrupt(column, error))
}

/// Converts a domain counter for an `INTEGER` column.
pub(crate) fn to_i32(name: &str, value: u32) -> Result<i32, RepositoryError> {
    i32::try_from(value).map_err(|_| RepositoryError::Invalid(format!("{name} is too large")))
}
