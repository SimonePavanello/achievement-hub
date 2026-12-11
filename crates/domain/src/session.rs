//! Signed-in sessions.

use chrono::{DateTime, TimeDelta, Utc};

use crate::ids::{SessionId, UserId};

/// How long sessions live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    /// Absolute lifetime: the session ends this long after sign-in, whatever the activity.
    pub lifetime: TimeDelta,
    /// The session ends after this long without activity.
    pub idle_timeout: TimeDelta,
    /// Activity is recorded at most this often, to avoid a database write per request.
    pub touch_interval: TimeDelta,
}

impl SessionPolicy {
    /// 30 days absolute, 7 days idle, activity recorded every 5 minutes.
    pub const DEFAULT: SessionPolicy = SessionPolicy {
        lifetime: TimeDelta::days(30),
        idle_timeout: TimeDelta::days(7),
        touch_interval: TimeDelta::minutes(5),
    };
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A signed-in session. The secret token is not part of it: only its hash is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: SessionId,
    pub user_id: UserId,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    /// End of the absolute lifetime.
    pub expires_at: DateTime<Utc>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

impl Session {
    /// Starts a session for `user_id`.
    pub fn start(
        user_id: UserId,
        policy: &SessionPolicy,
        now: DateTime<Utc>,
        ip: Option<String>,
        user_agent: Option<String>,
    ) -> Self {
        Self {
            id: SessionId::new(),
            user_id,
            created_at: now,
            last_seen_at: now,
            expires_at: now + policy.lifetime,
            ip,
            user_agent,
        }
    }

    /// When the session ends if nothing else happens: the earlier of the absolute and the idle
    /// expiry.
    pub fn ends_at(&self, policy: &SessionPolicy) -> DateTime<Utc> {
        self.expires_at.min(self.last_seen_at + policy.idle_timeout)
    }

    /// `true` while the session can authenticate requests.
    pub fn is_valid(&self, policy: &SessionPolicy, now: DateTime<Utc>) -> bool {
        now < self.ends_at(policy)
    }

    /// `true` if the activity timestamp is old enough to be refreshed.
    pub fn needs_touch(&self, policy: &SessionPolicy, now: DateTime<Utc>) -> bool {
        now - self.last_seen_at >= policy.touch_interval
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
    }

    fn session() -> Session {
        Session::start(
            UserId::new(),
            &SessionPolicy::DEFAULT,
            at(1, 12),
            None,
            None,
        )
    }

    #[test]
    fn sessions_expire_after_inactivity() {
        let policy = SessionPolicy::DEFAULT;
        let session = session();
        assert!(session.is_valid(&policy, at(7, 12)));
        assert!(
            !session.is_valid(&policy, at(8, 12)),
            "7 days without activity"
        );
    }

    #[test]
    fn activity_never_extends_the_absolute_lifetime() {
        let policy = SessionPolicy::DEFAULT;
        let mut session = session();
        session.last_seen_at = at(30, 12);
        assert_eq!(session.ends_at(&policy), at(31, 12));
        assert!(!session.is_valid(&policy, at(31, 12)));
    }

    #[test]
    fn activity_is_recorded_at_most_every_five_minutes() {
        let policy = SessionPolicy::DEFAULT;
        let session = session();
        assert!(!session.needs_touch(&policy, at(1, 12) + TimeDelta::minutes(4)));
        assert!(session.needs_touch(&policy, at(1, 12) + TimeDelta::minutes(5)));
    }
}
