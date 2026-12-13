//! Provider-independent domain model of AchievementHub.
//!
//! This crate is pure: no I/O, no async runtime, no HTTP or database types. Everything that is
//! specific to Steam, RetroAchievements or any other service lives in provider adapters and is
//! translated into these types at the boundary.
//!
//! * [`Field`]: explicit availability semantics for provider-sourced data
//!   (available / unavailable / unsupported / not synced).
//! * Identity: AchievementHub IDs ([`ids`]), provider-assigned IDs ([`external`]),
//!   [`ProviderId`].
//! * Metrics: [`ScoreKind`], [`Score`], [`ScoreTotals`], never summed across kinds.
//! * Entities: [`User`], [`Session`], [`GamingAccount`], [`Game`], [`ProviderGame`],
//!   [`Achievement`], [`Unlock`], [`GameProgress`], [`SyncRun`], [`AuditEvent`].
//! * Storage boundary: the `*Record` types hold values as stored; their `resolve` functions
//!   rebuild `Field` states from a provider's [`FieldSupport`].

mod macros;

pub mod account;
pub mod achievement;
pub mod audit;
pub mod catalog;
pub mod collection;
pub mod external;
pub mod field;
pub mod ids;
pub mod percentage;
pub mod progress;
pub mod provider;
pub mod score;
pub mod session;
pub mod sync;
pub mod user;

mod slug;

pub use account::{AccountOwnership, AccountStatus, GamingAccount};
pub use achievement::{AchievementCategory, TrophyGrade, UnlockVariant};
pub use audit::{AuditAction, AuditEvent, AuditTarget};
pub use catalog::{
    Achievement, AchievementRecord, FieldSupport, Game, GameLinkSource, ProviderGame, Unlock,
    UnlockRecord, normalize_title,
};
pub use collection::{CollectionGame, CollectionMapping, MappingError, MappingStatus, OTHER_PART};
pub use external::{ExternalAccountId, ExternalAchievementId, ExternalGameId, InvalidExternalId};
pub use field::Field;
pub use ids::{
    AchievementId, AuditEventId, GameId, GamingAccountId, LinkAttemptId, ProviderGameId, SessionId,
    SyncJobId, SyncRunId, UserId,
};
pub use percentage::{InvalidPercentage, Percentage};
pub use progress::{AwardKind, CompletionAward, GameProgress, GameProgressRecord};
pub use provider::{InvalidProviderId, ProviderId};
pub use score::{InvalidScoreKind, Score, ScoreError, ScoreKind, ScoreTotals};
pub use session::{Session, SessionPolicy};
pub use sync::{SyncFailure, SyncMode, SyncRun, SyncRunError, SyncStats, SyncStatus, SyncTrigger};
pub use user::{EmailAddress, User, UserError, UserRole};

/// A text value that does not name any variant of an enum (for example a corrupted database
/// value).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value {value:?}")]
pub struct UnknownVariant {
    pub kind: &'static str,
    pub value: String,
}
