use ah_application::domain::{EmailAddress, User, UserId};
use ah_application::persistence::{RepositoryError, UserRepository};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error};

const COLUMNS: &str = "id, email, display_name, role, created_at, disabled_at";

/// [`UserRepository`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgUserRepository {
    pool: PgPool,
}

impl PgUserRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn user_from_row(row: &PgRow) -> Result<User, RepositoryError> {
    let email: String = row.try_get("email").map_err(map_error)?;
    let role: String = row.try_get("role").map_err(map_error)?;
    Ok(User {
        id: UserId::from_uuid(row.try_get::<Uuid, _>("id").map_err(map_error)?),
        email: EmailAddress::new(email).map_err(|error| corrupt("email", error))?,
        display_name: row.try_get("display_name").map_err(map_error)?,
        role: role.parse().map_err(|error| corrupt("role", error))?,
        created_at: row
            .try_get::<DateTime<Utc>, _>("created_at")
            .map_err(map_error)?,
        disabled_at: row.try_get("disabled_at").map_err(map_error)?,
    })
}

#[async_trait]
impl UserRepository for PgUserRepository {
    async fn insert(
        &self,
        user: &User,
        password_hash: Option<&str>,
    ) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO users (id, email, display_name, role, password_hash, created_at,
                                disabled_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(user.id.as_uuid())
        .bind(user.email.as_str())
        .bind(&user.display_name)
        .bind(user.role.as_str())
        .bind(password_hash)
        .bind(user.created_at)
        .bind(user.disabled_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError> {
        let row = sqlx::query(&format!("SELECT {COLUMNS} FROM users WHERE id = $1"))
            .bind(id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(map_error)?;
        row.as_ref().map(user_from_row).transpose()
    }

    async fn find_by_email(&self, email: &EmailAddress) -> Result<Option<User>, RepositoryError> {
        Ok(self.find_for_login(email).await?.map(|(user, _)| user))
    }

    async fn find_for_login(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<(User, Option<String>)>, RepositoryError> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS}, password_hash FROM users WHERE lower(email) = lower($1)"
        ))
        .bind(email.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;
        row.as_ref()
            .map(|row| {
                let hash: Option<String> = row.try_get("password_hash").map_err(map_error)?;
                Ok((user_from_row(row)?, hash))
            })
            .transpose()
    }

    async fn count(&self) -> Result<u64, RepositoryError> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(map_error)?;
        u64::try_from(count).map_err(|error| corrupt("count", error))
    }
}
