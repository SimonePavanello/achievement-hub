//! Synchronization history.

use chrono::{DateTime, Utc};

use crate::ids::{GamingAccountId, SyncRunId};
use crate::macros::string_enum;

string_enum! {
    /// What started a synchronization.
    pub enum SyncTrigger {
        Manual => "manual",
        Scheduled => "scheduled",
    }
}

string_enum! {
    /// How much a synchronization fetches.
    pub enum SyncMode {
        /// Every game in the library.
        Full => "full",
        /// Only what changed since the last run.
        Incremental => "incremental",
    }
}

string_enum! {
    /// State of a synchronization run.
    pub enum SyncStatus {
        Running => "running",
        Succeeded => "succeeded",
        /// Some games failed; the others were stored.
        Partial => "partial",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

impl SyncStatus {
    /// `true` for every state except `Running`.
    pub fn is_finished(self) -> bool {
        self != SyncStatus::Running
    }
}

/// Counters of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncStats {
    pub games_synced: u32,
    pub achievements_upserted: u32,
    pub unlocks_recorded: u32,
    pub api_calls: u32,
}

/// Why a run failed. `message` is sanitized: no keys, tokens or URLs with query strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncFailure {
    /// Classified error, for example `rate_limited` or `private_profile`.
    pub kind: String,
    pub message: String,
}

/// Invalid transitions of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SyncRunError {
    #[error("the run has already finished")]
    AlreadyFinished,
    #[error("a run can only finish with a final status")]
    NotAFinalStatus,
    #[error("a failed run needs a failure description")]
    MissingFailure,
    #[error("only failed or partial runs carry a failure description")]
    UnexpectedFailure,
    #[error("a run cannot finish before it started")]
    FinishedBeforeStart,
}

/// One synchronization of one gaming account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRun {
    pub id: SyncRunId,
    pub gaming_account_id: GamingAccountId,
    pub trigger: SyncTrigger,
    pub mode: SyncMode,
    pub status: SyncStatus,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub stats: SyncStats,
    pub failure: Option<SyncFailure>,
}

impl SyncRun {
    /// A run that has just started.
    pub fn start(
        gaming_account_id: GamingAccountId,
        trigger: SyncTrigger,
        mode: SyncMode,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id: SyncRunId::new(),
            gaming_account_id,
            trigger,
            mode,
            status: SyncStatus::Running,
            started_at: now,
            finished_at: None,
            stats: SyncStats::default(),
            failure: None,
        }
    }

    /// Records the outcome. A run finishes exactly once, with a final status; failed runs
    /// must say why, and successful or cancelled runs must not carry a failure.
    pub fn finish(
        &mut self,
        status: SyncStatus,
        stats: SyncStats,
        failure: Option<SyncFailure>,
        now: DateTime<Utc>,
    ) -> Result<(), SyncRunError> {
        if self.status.is_finished() {
            return Err(SyncRunError::AlreadyFinished);
        }
        if !status.is_finished() {
            return Err(SyncRunError::NotAFinalStatus);
        }
        if now < self.started_at {
            return Err(SyncRunError::FinishedBeforeStart);
        }
        match (status, failure.is_some()) {
            (SyncStatus::Failed, false) => return Err(SyncRunError::MissingFailure),
            (SyncStatus::Succeeded | SyncStatus::Cancelled, true) => {
                return Err(SyncRunError::UnexpectedFailure);
            }
            _ => {}
        }
        self.status = status;
        self.stats = stats;
        self.failure = failure;
        self.finished_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;

    fn run() -> SyncRun {
        SyncRun::start(
            GamingAccountId::new(),
            SyncTrigger::Manual,
            SyncMode::Full,
            Utc::now(),
        )
    }

    fn failure() -> SyncFailure {
        SyncFailure {
            kind: "rate_limited".into(),
            message: "rate limited by the provider".into(),
        }
    }

    #[test]
    fn runs_start_running() {
        let run = run();
        assert_eq!(run.status, SyncStatus::Running);
        assert_eq!(run.finished_at, None);
    }

    #[test]
    fn finishes_once_with_a_final_status() {
        let mut run = run();
        let later = run.started_at + TimeDelta::seconds(5);
        let stats = SyncStats {
            games_synced: 3,
            ..SyncStats::default()
        };
        run.finish(SyncStatus::Succeeded, stats, None, later)
            .unwrap();
        assert_eq!(run.finished_at, Some(later));
        assert_eq!(run.stats.games_synced, 3);
        assert_eq!(
            run.finish(SyncStatus::Failed, stats, Some(failure()), later),
            Err(SyncRunError::AlreadyFinished)
        );
    }

    #[test]
    fn validates_failure_descriptions_and_times() {
        // Comfortably after the runs created below start.
        let now = Utc::now() + TimeDelta::minutes(1);
        assert_eq!(
            run().finish(SyncStatus::Running, SyncStats::default(), None, now),
            Err(SyncRunError::NotAFinalStatus)
        );
        assert_eq!(
            run().finish(SyncStatus::Failed, SyncStats::default(), None, now),
            Err(SyncRunError::MissingFailure)
        );
        assert_eq!(
            run().finish(
                SyncStatus::Succeeded,
                SyncStats::default(),
                Some(failure()),
                now
            ),
            Err(SyncRunError::UnexpectedFailure)
        );
        let mut early = run();
        let before = early.started_at - TimeDelta::seconds(1);
        assert_eq!(
            early.finish(SyncStatus::Cancelled, SyncStats::default(), None, before),
            Err(SyncRunError::FinishedBeforeStart)
        );
        assert!(
            run()
                .finish(
                    SyncStatus::Partial,
                    SyncStats::default(),
                    Some(failure()),
                    now + TimeDelta::seconds(1)
                )
                .is_ok()
        );
    }
}
