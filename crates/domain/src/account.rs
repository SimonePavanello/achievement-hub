//! Gaming accounts that users link to AchievementHub.

use chrono::{DateTime, Utc};

use crate::external::ExternalAccountId;
use crate::ids::{GamingAccountId, UserId};
use crate::macros::string_enum;
use crate::provider::ProviderId;

string_enum! {
    /// How strongly a link proves that the user owns the account.
    pub enum AccountOwnership {
        /// The provider authenticated the user (OpenID, OAuth).
        Verified => "verified",
        /// The user named a public profile; only public data is read.
        PublicProfile => "public_profile",
    }
}

string_enum! {
    /// Whether the account can be synchronized.
    pub enum AccountStatus {
        /// Syncs normally.
        Active => "active",
        /// Something only the user can fix: credentials expired or the profile is private.
        NeedsAttention => "needs_attention",
        /// Paused by the user.
        Disabled => "disabled",
    }
}

/// A user's account on a gaming provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamingAccount {
    pub id: GamingAccountId,
    pub user_id: UserId,
    pub provider: ProviderId,
    pub external_id: ExternalAccountId,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub profile_url: Option<String>,
    pub ownership: AccountOwnership,
    pub status: AccountStatus,
    pub linked_at: DateTime<Utc>,
    pub last_synced_at: Option<DateTime<Utc>>,
}

impl GamingAccount {
    /// A newly linked, active account that has never been synchronized.
    pub fn link(
        user_id: UserId,
        provider: ProviderId,
        external_id: ExternalAccountId,
        ownership: AccountOwnership,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id: GamingAccountId::new(),
            user_id,
            provider,
            external_id,
            display_name: None,
            avatar_url: None,
            profile_url: None,
            ownership,
            status: AccountStatus::Active,
            linked_at: now,
            last_synced_at: None,
        }
    }

    /// `true` if the scheduler may synchronize this account.
    pub fn is_syncable(&self) -> bool {
        self.status == AccountStatus::Active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_accounts_start_active_and_unsynced() {
        let account = GamingAccount::link(
            UserId::new(),
            ProviderId::new("steam").unwrap(),
            ExternalAccountId::new("76561197960287930").unwrap(),
            AccountOwnership::Verified,
            Utc::now(),
        );
        assert!(account.is_syncable());
        assert_eq!(account.last_synced_at, None);
    }

    #[test]
    fn statuses_have_stable_names() {
        assert_eq!(AccountStatus::NeedsAttention.as_str(), "needs_attention");
        assert_eq!(
            "public_profile".parse::<AccountOwnership>().unwrap(),
            AccountOwnership::PublicProfile
        );
    }
}
