//! In-memory implementations of the ports, for tests of this crate and of the layers above
//! (enable the `testing` feature). Not secure and not meant for production.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use ah_domain::{
    AuditEvent, EmailAddress, GamingAccount, GamingAccountId, Session, SessionId, User, UserId,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};

use crate::auth::{AuthError, PasswordHasher, SessionTokens};
use crate::persistence::{
    AuditLog, GamingAccountRepository, RepositoryError, SessionRepository, UserRepository,
};
use crate::secrets::EncryptedSecret;

/// Users and their password hashes.
#[derive(Debug, Default)]
pub struct InMemoryUsers(pub Mutex<Vec<(User, Option<String>)>>);

#[async_trait]
impl UserRepository for InMemoryUsers {
    async fn insert(&self, user: &User, hash: Option<&str>) -> Result<(), RepositoryError> {
        let mut rows = self.0.lock().unwrap();
        if rows
            .iter()
            .any(|(other, _)| other.email.normalized() == user.email.normalized())
        {
            return Err(RepositoryError::Conflict("uq_users_email".into()));
        }
        rows.push((user.clone(), hash.map(str::to_owned)));
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(user, _)| user.id == id)
            .map(|(user, _)| user.clone()))
    }

    async fn find_by_email(&self, email: &EmailAddress) -> Result<Option<User>, RepositoryError> {
        Ok(self.find_for_login(email).await?.map(|(user, _)| user))
    }

    async fn find_for_login(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<(User, Option<String>)>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(user, _)| user.email.normalized() == email.normalized())
            .cloned())
    }

    async fn count(&self) -> Result<u64, RepositoryError> {
        Ok(self.0.lock().unwrap().len() as u64)
    }
}

/// Sessions keyed by token hash.
#[derive(Debug, Default)]
pub struct InMemorySessions(pub Mutex<HashMap<Vec<u8>, Session>>);

#[async_trait]
impl SessionRepository for InMemorySessions {
    async fn insert(&self, session: &Session, hash: &[u8]) -> Result<(), RepositoryError> {
        self.0
            .lock()
            .unwrap()
            .insert(hash.to_vec(), session.clone());
        Ok(())
    }

    async fn find_by_token_hash(&self, hash: &[u8]) -> Result<Option<Session>, RepositoryError> {
        Ok(self.0.lock().unwrap().get(hash).cloned())
    }

    async fn touch(&self, id: SessionId, now: DateTime<Utc>) -> Result<(), RepositoryError> {
        for session in self.0.lock().unwrap().values_mut() {
            if session.id == id {
                session.last_seen_at = now;
            }
        }
        Ok(())
    }

    async fn delete(&self, id: SessionId) -> Result<(), RepositoryError> {
        let mut sessions = self.0.lock().unwrap();
        let before = sessions.len();
        sessions.retain(|_, session| session.id != id);
        if sessions.len() == before {
            Err(RepositoryError::NotFound)
        } else {
            Ok(())
        }
    }

    async fn delete_expired(
        &self,
        now: DateTime<Utc>,
        idle_cutoff: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        let mut sessions = self.0.lock().unwrap();
        let before = sessions.len();
        sessions
            .retain(|_, session| session.expires_at > now && session.last_seen_at > idle_cutoff);
        Ok((before - sessions.len()) as u64)
    }
}

/// Audit events in insertion order.
#[derive(Debug, Default)]
pub struct InMemoryAuditLog(pub Mutex<Vec<AuditEvent>>);

impl InMemoryAuditLog {
    /// The recorded actions, oldest first.
    pub fn actions(&self) -> Vec<&'static str> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.action.as_str())
            .collect()
    }
}

#[async_trait]
impl AuditLog for InMemoryAuditLog {
    async fn record(&self, event: &AuditEvent) -> Result<(), RepositoryError> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }

    async fn recent(&self, limit: u32) -> Result<Vec<AuditEvent>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .take(limit as usize)
            .cloned()
            .collect())
    }
}

/// Gaming accounts, without credentials.
#[derive(Debug, Default)]
pub struct InMemoryAccounts(pub Mutex<Vec<GamingAccount>>);

#[async_trait]
impl GamingAccountRepository for InMemoryAccounts {
    async fn insert(&self, account: &GamingAccount) -> Result<(), RepositoryError> {
        self.0.lock().unwrap().push(account.clone());
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<GamingAccount>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|account| account.id == id)
            .cloned())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<GamingAccount>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|account| account.user_id == user_id)
            .cloned()
            .collect())
    }

    async fn update(&self, account: &GamingAccount) -> Result<(), RepositoryError> {
        let mut accounts = self.0.lock().unwrap();
        let stored = accounts
            .iter_mut()
            .find(|stored| stored.id == account.id)
            .ok_or(RepositoryError::NotFound)?;
        *stored = account.clone();
        Ok(())
    }

    async fn delete(&self, id: GamingAccountId) -> Result<(), RepositoryError> {
        let mut accounts = self.0.lock().unwrap();
        let before = accounts.len();
        accounts.retain(|account| account.id != id);
        if accounts.len() == before {
            Err(RepositoryError::NotFound)
        } else {
            Ok(())
        }
    }

    async fn set_credential(
        &self,
        _: GamingAccountId,
        _: Option<&EncryptedSecret>,
    ) -> Result<(), RepositoryError> {
        Ok(())
    }

    async fn credential(
        &self,
        _: GamingAccountId,
    ) -> Result<Option<EncryptedSecret>, RepositoryError> {
        Ok(None)
    }
}

/// Reversible "hash" (`hashed:<password>`). Counts verifications made without a stored hash.
#[derive(Debug, Default)]
pub struct PlainHasher {
    pub blind_verifications: AtomicU32,
}

#[async_trait]
impl PasswordHasher for PlainHasher {
    async fn hash(&self, password: &SecretString) -> Result<String, AuthError> {
        Ok(format!("hashed:{}", password.expose_secret()))
    }

    async fn verify(&self, password: &SecretString, hash: Option<&str>) -> bool {
        match hash {
            Some(hash) => hash == format!("hashed:{}", password.expose_secret()),
            None => {
                self.blind_verifications.fetch_add(1, Ordering::SeqCst);
                false
            }
        }
    }
}

/// Predictable tokens: `token-0`, `token-1`, ...
#[derive(Debug, Default)]
pub struct SequentialTokens(AtomicU32);

impl SessionTokens for SequentialTokens {
    fn generate(&self) -> (SecretString, Vec<u8>) {
        let token = format!("token-{}", self.0.fetch_add(1, Ordering::SeqCst));
        let hash = self.hash(&token);
        (SecretString::from(token), hash)
    }

    fn hash(&self, token: &str) -> Vec<u8> {
        format!("h({token})").into_bytes()
    }
}
