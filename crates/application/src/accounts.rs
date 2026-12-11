//! A user's linked gaming accounts.

use std::sync::Arc;

use ah_domain::{AuditAction, AuditEvent, GamingAccount, GamingAccountId, User};
use chrono::{DateTime, Utc};

use crate::auth::ClientInfo;
use crate::persistence::{AuditLog, GamingAccountRepository, RepositoryError};

/// Why an account operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    /// The account does not exist or belongs to someone else (the two are not distinguished).
    #[error("gaming account not found")]
    NotFound,
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

/// Lists and unlinks the gaming accounts of the signed-in user.
pub struct AccountService {
    accounts: Arc<dyn GamingAccountRepository>,
    audit: Arc<dyn AuditLog>,
}

impl AccountService {
    pub fn new(accounts: Arc<dyn GamingAccountRepository>, audit: Arc<dyn AuditLog>) -> Self {
        Self { accounts, audit }
    }

    /// The user's accounts, oldest link first.
    pub async fn list(&self, user: &User) -> Result<Vec<GamingAccount>, AccountError> {
        Ok(self.accounts.list_for_user(user.id).await?)
    }

    /// Unlinks one of the user's accounts, with its unlocks, progress and credential.
    pub async fn unlink(
        &self,
        user: &User,
        account_id: GamingAccountId,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<(), AccountError> {
        let account = self
            .accounts
            .find_by_id(account_id)
            .await?
            .filter(|account| account.user_id == user.id)
            .ok_or(AccountError::NotFound)?;
        match self.accounts.delete(account.id).await {
            Ok(()) => {}
            Err(RepositoryError::NotFound) => return Err(AccountError::NotFound),
            Err(error) => return Err(error.into()),
        }
        let event = AuditEvent::new(AuditAction::GamingAccountUnlinked, now)
            .with_actor(user.id)
            .with_target("gaming_account", account.id.to_string())
            .with_client(client.ip.clone(), client.user_agent.clone())
            .with_metadata("provider", account.provider.as_str());
        if let Err(error) = self.audit.record(&event).await {
            tracing::error!(error = %error, "could not write the audit log");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ah_domain::{AccountOwnership, EmailAddress, ExternalAccountId, ProviderId};
    use chrono::TimeZone;

    use super::*;
    use crate::testing::{InMemoryAccounts, InMemoryAuditLog};

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, 12, 0, 0).unwrap()
    }

    fn user(name: &str) -> User {
        let email = EmailAddress::new(format!("{name}@example.org")).unwrap();
        User::new(email, name, now()).unwrap()
    }

    #[tokio::test]
    async fn users_only_see_and_unlink_their_own_accounts() {
        let accounts = Arc::new(InMemoryAccounts::default());
        let audit = Arc::new(InMemoryAuditLog::default());
        let service = AccountService::new(accounts.clone(), audit.clone());
        let (alice, bob) = (user("alice"), user("bob"));
        let account = GamingAccount::link(
            alice.id,
            ProviderId::new("steam").unwrap(),
            ExternalAccountId::new("76561197960287930").unwrap(),
            AccountOwnership::Verified,
            now(),
        );
        accounts.insert(&account).await.unwrap();

        assert_eq!(service.list(&alice).await.unwrap(), vec![account.clone()]);
        assert!(service.list(&bob).await.unwrap().is_empty());

        let client = ClientInfo::default();
        assert_eq!(
            service.unlink(&bob, account.id, &client, now()).await,
            Err(AccountError::NotFound),
            "someone else's account looks like a missing one"
        );
        service
            .unlink(&alice, account.id, &client, now())
            .await
            .unwrap();
        assert!(service.list(&alice).await.unwrap().is_empty());
        assert_eq!(audit.actions(), vec!["gaming_account.unlinked"]);
        assert_eq!(
            service.unlink(&alice, account.id, &client, now()).await,
            Err(AccountError::NotFound)
        );
    }
}
