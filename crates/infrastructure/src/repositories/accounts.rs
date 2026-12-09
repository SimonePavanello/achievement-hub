use ah_application::domain::{
    ExternalAccountId, GamingAccount, GamingAccountId, ProviderId, UserId,
};
use ah_application::persistence::{GamingAccountRepository, RepositoryError};
use ah_application::secrets::EncryptedSecret;
use async_trait::async_trait;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{corrupt, map_error};

const COLUMNS: &str = "id, user_id, provider_id, external_account_id, display_name, avatar_url, \
                       profile_url, ownership, status, linked_at, last_synced_at";

/// [`GamingAccountRepository`] backed by PostgreSQL.
#[derive(Debug, Clone)]
pub struct PgGamingAccountRepository {
    pool: PgPool,
}

impl PgGamingAccountRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn account_from_row(row: &PgRow) -> Result<GamingAccount, RepositoryError> {
    let text = |column: &str| row.try_get::<String, _>(column).map_err(map_error);
    Ok(GamingAccount {
        id: GamingAccountId::from_uuid(row.try_get::<Uuid, _>("id").map_err(map_error)?),
        user_id: UserId::from_uuid(row.try_get::<Uuid, _>("user_id").map_err(map_error)?),
        provider: ProviderId::new(text("provider_id")?)
            .map_err(|error| corrupt("provider_id", error))?,
        external_id: ExternalAccountId::new(text("external_account_id")?)
            .map_err(|error| corrupt("external_account_id", error))?,
        display_name: row.try_get("display_name").map_err(map_error)?,
        avatar_url: row.try_get("avatar_url").map_err(map_error)?,
        profile_url: row.try_get("profile_url").map_err(map_error)?,
        ownership: text("ownership")?
            .parse()
            .map_err(|error| corrupt("ownership", error))?,
        status: text("status")?
            .parse()
            .map_err(|error| corrupt("status", error))?,
        linked_at: row.try_get("linked_at").map_err(map_error)?,
        last_synced_at: row.try_get("last_synced_at").map_err(map_error)?,
    })
}

#[async_trait]
impl GamingAccountRepository for PgGamingAccountRepository {
    async fn insert(&self, account: &GamingAccount) -> Result<(), RepositoryError> {
        sqlx::query(&format!(
            "INSERT INTO gaming_accounts ({COLUMNS})
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"
        ))
        .bind(account.id.as_uuid())
        .bind(account.user_id.as_uuid())
        .bind(account.provider.as_str())
        .bind(account.external_id.as_str())
        .bind(&account.display_name)
        .bind(&account.avatar_url)
        .bind(&account.profile_url)
        .bind(account.ownership.as_str())
        .bind(account.status.as_str())
        .bind(account.linked_at)
        .bind(account.last_synced_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<GamingAccount>, RepositoryError> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM gaming_accounts WHERE id = $1"
        ))
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?;
        row.as_ref().map(account_from_row).transpose()
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<GamingAccount>, RepositoryError> {
        let rows = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM gaming_accounts WHERE user_id = $1 ORDER BY linked_at, id"
        ))
        .bind(user_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(map_error)?;
        rows.iter().map(account_from_row).collect()
    }

    async fn update(&self, account: &GamingAccount) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE gaming_accounts
             SET display_name = $2, avatar_url = $3, profile_url = $4, status = $5,
                 last_synced_at = $6, updated_at = now()
             WHERE id = $1",
        )
        .bind(account.id.as_uuid())
        .bind(&account.display_name)
        .bind(&account.avatar_url)
        .bind(&account.profile_url)
        .bind(account.status.as_str())
        .bind(account.last_synced_at)
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }

    async fn delete(&self, id: GamingAccountId) -> Result<(), RepositoryError> {
        let result = sqlx::query("DELETE FROM gaming_accounts WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }

    async fn set_credential(
        &self,
        id: GamingAccountId,
        credential: Option<&EncryptedSecret>,
    ) -> Result<(), RepositoryError> {
        let result = sqlx::query(
            "UPDATE gaming_accounts
             SET credential_ciphertext = $2, credential_key_id = $3, updated_at = now()
             WHERE id = $1",
        )
        .bind(id.as_uuid())
        .bind(credential.map(|secret| secret.ciphertext.as_slice()))
        .bind(credential.map(|secret| secret.key_id.as_str()))
        .execute(&self.pool)
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err(RepositoryError::NotFound);
        }
        Ok(())
    }

    async fn credential(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<EncryptedSecret>, RepositoryError> {
        let row = sqlx::query(
            "SELECT credential_ciphertext, credential_key_id FROM gaming_accounts WHERE id = $1",
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_error)?
        .ok_or(RepositoryError::NotFound)?;
        let ciphertext: Option<Vec<u8>> =
            row.try_get("credential_ciphertext").map_err(map_error)?;
        let key_id: Option<String> = row.try_get("credential_key_id").map_err(map_error)?;
        Ok(ciphertext
            .zip(key_id)
            .map(|(ciphertext, key_id)| EncryptedSecret { key_id, ciphertext }))
    }
}
