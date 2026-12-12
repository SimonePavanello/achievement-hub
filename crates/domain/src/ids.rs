//! AchievementHub's own identifiers (UUIDv7). Provider-assigned identifiers live in
//! [`crate::external`].

use crate::macros::uuid_id;

uuid_id!(
    /// An AchievementHub user.
    UserId
);
uuid_id!(
    /// A gaming account linked by a user.
    GamingAccountId
);
uuid_id!(
    /// A canonical, provider-independent game ("The Witcher 3").
    GameId
);
uuid_id!(
    /// A game as one provider knows it (for example a Steam app).
    ProviderGameId
);
uuid_id!(
    /// One achievement or trophy of one provider game.
    AchievementId
);
uuid_id!(
    /// One synchronization run of one gaming account.
    SyncRunId
);
uuid_id!(
    /// A signed-in session of a user.
    SessionId
);
uuid_id!(
    /// One entry of the audit log.
    AuditEventId
);
uuid_id!(
    /// A pending request to link a gaming account (OpenID or OAuth round trip).
    LinkAttemptId
);
uuid_id!(
    /// A queued or running synchronization of a gaming account.
    SyncJobId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_unique_and_time_ordered() {
        let first = UserId::new();
        let second = UserId::new();
        assert_ne!(first, second);
        assert!(first < second, "UUIDv7 sorts by creation time");
        assert_eq!(first.as_uuid().get_version_num(), 7);
    }

    #[test]
    fn serializes_as_a_plain_uuid() {
        let uuid = uuid::Uuid::nil();
        let id = GameId::from_uuid(uuid);
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"00000000-0000-0000-0000-000000000000\""
        );
        assert_eq!(uuid::Uuid::from(id), uuid);
    }
}
