//! Encryption of stored credentials.
//!
//! Credentials that AchievementHub must keep (a user's own provider API key, later OAuth refresh
//! tokens) are stored only as ciphertext. The [`SecretCipher`] port is implemented with
//! AES-256-GCM in the infrastructure layer. Every ciphertext is bound to a [`SecretContext`], so
//! it cannot be copied to another row and decrypted there.

use std::sync::Arc;

use ah_domain::GamingAccountId;
use secrecy::SecretString;

use crate::persistence::{GamingAccountRepository, RepositoryError};

/// A secret encrypted at rest, with the ID of the key that encrypted it (for key rotation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedSecret {
    pub key_id: String,
    pub ciphertext: Vec<u8>,
}

/// What a ciphertext belongs to. Used as authenticated associated data: decrypting with a
/// different context fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretContext(String);

impl SecretContext {
    /// The credential of one gaming account.
    pub fn gaming_account(id: GamingAccountId) -> Self {
        Self(format!("gaming_account:{id}:credential"))
    }

    /// The bytes authenticated together with the ciphertext.
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// Encryption failures. Messages never contain key material or plaintext.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CipherError {
    #[error("no encryption key is configured (set AH_ENCRYPTION_KEY)")]
    NotConfigured,
    #[error("the secret was encrypted with key {0:?}, which is not configured")]
    UnknownKey(String),
    #[error("the secret could not be decrypted: wrong key, wrong context or tampered data")]
    Decryption,
    #[error("the secret could not be encrypted")]
    Encryption,
}

/// Environment variable with the key that encrypts stored credentials.
pub const ENCRYPTION_KEY_SETTING: &str = "AH_ENCRYPTION_KEY";

/// Port: authenticated encryption of secrets.
pub trait SecretCipher: Send + Sync {
    /// `true` if a key is configured, so secrets can be encrypted.
    fn is_configured(&self) -> bool;

    fn encrypt(
        &self,
        secret: &SecretString,
        context: &SecretContext,
    ) -> Result<EncryptedSecret, CipherError>;

    fn decrypt(
        &self,
        encrypted: &EncryptedSecret,
        context: &SecretContext,
    ) -> Result<SecretString, CipherError>;
}

/// Why a credential could not be stored or loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    #[error(transparent)]
    Cipher(#[from] CipherError),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// Stores and loads gaming-account credentials, encrypted at rest.
pub struct CredentialVault {
    cipher: Arc<dyn SecretCipher>,
    accounts: Arc<dyn GamingAccountRepository>,
}

impl CredentialVault {
    pub fn new(cipher: Arc<dyn SecretCipher>, accounts: Arc<dyn GamingAccountRepository>) -> Self {
        Self { cipher, accounts }
    }

    /// `true` if this instance can store credentials: an encryption key is configured.
    pub fn can_store(&self) -> bool {
        self.cipher.is_configured()
    }

    /// Encrypts and stores the account's credential, replacing any previous one.
    pub async fn store(
        &self,
        account_id: GamingAccountId,
        credential: &SecretString,
    ) -> Result<(), VaultError> {
        let encrypted = self
            .cipher
            .encrypt(credential, &SecretContext::gaming_account(account_id))?;
        self.accounts
            .set_credential(account_id, Some(&encrypted))
            .await?;
        Ok(())
    }

    /// Loads and decrypts the account's credential, if it has one.
    pub async fn load(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Option<SecretString>, VaultError> {
        let Some(encrypted) = self.accounts.credential(account_id).await? else {
            return Ok(None);
        };
        let credential = self
            .cipher
            .decrypt(&encrypted, &SecretContext::gaming_account(account_id))?;
        Ok(Some(credential))
    }

    /// Deletes the account's credential.
    pub async fn clear(&self, account_id: GamingAccountId) -> Result<(), VaultError> {
        self.accounts.set_credential(account_id, None).await?;
        Ok(())
    }
}
