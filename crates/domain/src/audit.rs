//! Audit log of security-relevant actions.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::ids::{AuditEventId, UserId};
use crate::macros::string_enum;

string_enum! {
    /// What happened. Names are stable: they are stored and can be filtered on.
    pub enum AuditAction {
        UserRegistered => "user.registered",
        LoginSucceeded => "auth.login_succeeded",
        LoginFailed => "auth.login_failed",
        LoginThrottled => "auth.login_throttled",
        LoggedOut => "auth.logged_out",
        ProviderConfigUpdated => "provider_config.updated",
        GamingAccountLinked => "gaming_account.linked",
        GamingAccountLinkFailed => "gaming_account.link_failed",
        GamingAccountUnlinked => "gaming_account.unlinked",
    }
}

/// The object an action was performed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditTarget {
    /// Kind of object, for example `user` or `provider`.
    pub kind: String,
    pub id: String,
}

/// One audit log entry. It must never contain secrets (passwords, tokens, keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub id: AuditEventId,
    pub occurred_at: DateTime<Utc>,
    pub action: AuditAction,
    /// The signed-in user who acted, when known.
    pub actor: Option<UserId>,
    pub target: Option<AuditTarget>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// Extra details, as plain text values.
    pub metadata: BTreeMap<String, String>,
}

impl AuditEvent {
    /// A new event with no actor, target or metadata.
    pub fn new(action: AuditAction, now: DateTime<Utc>) -> Self {
        Self {
            id: AuditEventId::new(),
            occurred_at: now,
            action,
            actor: None,
            target: None,
            ip: None,
            user_agent: None,
            metadata: BTreeMap::new(),
        }
    }

    pub fn with_actor(mut self, actor: UserId) -> Self {
        self.actor = Some(actor);
        self
    }

    pub fn with_target(mut self, kind: impl Into<String>, id: impl Into<String>) -> Self {
        self.target = Some(AuditTarget {
            kind: kind.into(),
            id: id.into(),
        });
        self
    }

    pub fn with_client(mut self, ip: Option<String>, user_agent: Option<String>) -> Self {
        self.ip = ip;
        self.user_agent = user_agent;
        self
    }

    pub fn with_metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_events_with_stable_action_names() {
        let actor = UserId::new();
        let event = AuditEvent::new(AuditAction::LoginFailed, Utc::now())
            .with_actor(actor)
            .with_target("user", actor.to_string())
            .with_client(Some("203.0.113.7".into()), Some("Firefox".into()))
            .with_metadata("reason", "wrong_password");

        assert_eq!(event.action.as_str(), "auth.login_failed");
        assert_eq!(event.actor, Some(actor));
        assert_eq!(event.metadata["reason"], "wrong_password");
        assert_eq!(
            "provider_config.updated".parse::<AuditAction>().unwrap(),
            AuditAction::ProviderConfigUpdated
        );
    }
}
