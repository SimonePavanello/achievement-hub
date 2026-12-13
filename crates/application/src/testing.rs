//! In-memory implementations of the ports, for tests of this crate and of the layers above
//! (enable the `testing` feature). Not secure and not meant for production.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use ah_domain::{
    AchievementId, AchievementRecord, AuditEvent, EmailAddress, GameProgressRecord, GamingAccount,
    GamingAccountId, ProviderGame, ProviderGameId, ProviderId, Session, SessionId, SyncFailure,
    SyncJobId, SyncMode, SyncRun, SyncStatus, SyncTrigger, UnlockRecord, UnlockVariant, User,
    UserId,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};

use crate::auth::{AuthError, PasswordHasher, SessionTokens};
use crate::persistence::{
    AuditLog, GameSnapshot, GamingAccountRepository, LinkAttempt, LinkAttemptRepository,
    ProgressRepository, ProviderConfigOverrides, ProviderConfigRepository, RecentUnlockRecord,
    RepositoryError, SessionRepository, StoredSnapshot, SyncJob, SyncJobRepository, SyncJobStatus,
    SyncRunRepository, UserRepository,
};
use crate::provider_config::InstanceSettingSource;
use crate::secrets::{CipherError, EncryptedSecret, SecretCipher, SecretContext};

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

/// Gaming accounts and their encrypted credentials.
#[derive(Debug, Default)]
pub struct InMemoryAccounts(
    pub Mutex<Vec<GamingAccount>>,
    pub Mutex<HashMap<GamingAccountId, EncryptedSecret>>,
);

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
            self.1.lock().unwrap().remove(&id);
            Ok(())
        }
    }

    async fn set_credential(
        &self,
        id: GamingAccountId,
        credential: Option<&EncryptedSecret>,
    ) -> Result<(), RepositoryError> {
        if !self
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|account| account.id == id)
        {
            return Err(RepositoryError::NotFound);
        }
        let mut credentials = self.1.lock().unwrap();
        match credential {
            Some(credential) => credentials.insert(id, credential.clone()),
            None => credentials.remove(&id),
        };
        Ok(())
    }

    async fn credential(
        &self,
        id: GamingAccountId,
    ) -> Result<Option<EncryptedSecret>, RepositoryError> {
        Ok(self.1.lock().unwrap().get(&id).cloned())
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

/// Pending account links, with their state hashes.
#[derive(Debug, Default)]
pub struct InMemoryLinkAttempts(pub Mutex<Vec<(LinkAttempt, Vec<u8>)>>);

#[async_trait]
impl LinkAttemptRepository for InMemoryLinkAttempts {
    async fn insert(
        &self,
        attempt: &LinkAttempt,
        state_hash: &[u8],
    ) -> Result<(), RepositoryError> {
        self.0
            .lock()
            .unwrap()
            .push((attempt.clone(), state_hash.to_vec()));
        Ok(())
    }

    async fn take(
        &self,
        user: UserId,
        provider: &ProviderId,
        state_hash: &[u8],
    ) -> Result<Option<LinkAttempt>, RepositoryError> {
        let mut attempts = self.0.lock().unwrap();
        let position = attempts.iter().position(|(attempt, hash)| {
            attempt.user_id == user && &attempt.provider == provider && hash == state_hash
        });
        Ok(position.map(|index| attempts.remove(index).0))
    }

    async fn delete_expired(&self, now: DateTime<Utc>) -> Result<u64, RepositoryError> {
        let mut attempts = self.0.lock().unwrap();
        let before = attempts.len();
        attempts.retain(|(attempt, _)| attempt.expires_at > now);
        Ok((before - attempts.len()) as u64)
    }
}

/// Operator overrides of provider settings.
#[derive(Debug, Default)]
pub struct InMemoryProviderConfig(pub Mutex<Vec<ProviderConfigOverrides>>);

#[async_trait]
impl ProviderConfigRepository for InMemoryProviderConfig {
    async fn get(
        &self,
        provider: &ProviderId,
    ) -> Result<Option<ProviderConfigOverrides>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|overrides| &overrides.provider == provider)
            .cloned())
    }

    async fn list(&self) -> Result<Vec<ProviderConfigOverrides>, RepositoryError> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn upsert(&self, overrides: &ProviderConfigOverrides) -> Result<(), RepositoryError> {
        let mut stored = self.0.lock().unwrap();
        stored.retain(|other| other.provider != overrides.provider);
        stored.push(overrides.clone());
        Ok(())
    }
}

/// Instance settings from a fixed map.
#[derive(Debug, Default)]
pub struct StaticInstanceSettings(pub HashMap<String, String>);

impl StaticInstanceSettings {
    pub fn with(key: &str, value: &str) -> Self {
        Self(HashMap::from([(key.to_owned(), value.to_owned())]))
    }
}

impl InstanceSettingSource for StaticInstanceSettings {
    fn get(&self, key: &str) -> Option<SecretString> {
        self.0
            .get(key)
            .map(|value| SecretString::from(value.clone()))
    }
}

/// A cipher without a key: every operation fails with `NotConfigured`.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnconfiguredCipher;

impl SecretCipher for UnconfiguredCipher {
    fn is_configured(&self) -> bool {
        false
    }

    fn encrypt(&self, _: &SecretString, _: &SecretContext) -> Result<EncryptedSecret, CipherError> {
        Err(CipherError::NotConfigured)
    }

    fn decrypt(&self, _: &EncryptedSecret, _: &SecretContext) -> Result<SecretString, CipherError> {
        Err(CipherError::NotConfigured)
    }
}

/// A configured cipher for tests: the "ciphertext" is the context and the secret, readable on
/// purpose so tests can check what was stored. Never use it outside tests.
#[derive(Debug, Default)]
pub struct VisibleCipher;

impl SecretCipher for VisibleCipher {
    fn is_configured(&self) -> bool {
        true
    }

    fn encrypt(
        &self,
        secret: &SecretString,
        context: &SecretContext,
    ) -> Result<EncryptedSecret, CipherError> {
        let mut ciphertext = context.as_bytes().to_vec();
        ciphertext.push(b'|');
        ciphertext.extend_from_slice(secret.expose_secret().as_bytes());
        Ok(EncryptedSecret {
            key_id: "test".into(),
            ciphertext,
        })
    }

    fn decrypt(
        &self,
        encrypted: &EncryptedSecret,
        context: &SecretContext,
    ) -> Result<SecretString, CipherError> {
        let prefix = [context.as_bytes(), b"|"].concat();
        encrypted
            .ciphertext
            .strip_prefix(prefix.as_slice())
            .and_then(|secret| String::from_utf8(secret.to_vec()).ok())
            .map(SecretString::from)
            .ok_or(CipherError::Decryption)
    }
}

/// Stored games, their progress per account, and each game's achievements and unlocks.
#[derive(Debug, Default)]
pub struct InMemoryProgress {
    pub games: Mutex<Vec<(GamingAccountId, ProviderGame, GameProgressRecord)>>,
    /// Achievement definitions per provider game, and unlocks per account and game.
    #[allow(clippy::type_complexity)]
    pub details: Mutex<HashMap<ProviderGameId, Vec<AchievementRecord>>>,
    #[allow(clippy::type_complexity)]
    pub unlocks: Mutex<HashMap<(GamingAccountId, ProviderGameId), Vec<UnlockRecord>>>,
}

#[async_trait]
impl ProgressRepository for InMemoryProgress {
    async fn store_game_snapshot(
        &self,
        snapshot: GameSnapshot<'_>,
    ) -> Result<StoredSnapshot, RepositoryError> {
        let mut rows = self.games.lock().unwrap();
        let external_id = &snapshot.game.game.external_id;
        let existing = rows.iter().position(|(account, game, _)| {
            *account == snapshot.account_id && &game.external_id == external_id
        });
        let id = existing.map_or_else(ProviderGameId::new, |index| rows[index].1.id);
        let game = ProviderGame {
            id,
            provider: snapshot.provider.clone(),
            external_id: external_id.clone(),
            title: snapshot.game.title.clone(),
            platform: snapshot.game.platform.value().cloned(),
            icon_url: snapshot.game.icon_url.value().map(ToString::to_string),
            cover_url: snapshot.game.cover_url.value().map(ToString::to_string),
            game: None,
            schema_synced_at: Some(snapshot.synced_at),
        };

        let mut details = self.details.lock().unwrap();
        let previous = details.remove(&id).unwrap_or_default();
        let records: Vec<AchievementRecord> = snapshot
            .achievements
            .achievements
            .iter()
            .map(|achievement| AchievementRecord {
                id: previous
                    .iter()
                    .find(|record| record.external_id == achievement.id)
                    .map_or_else(AchievementId::new, |record| record.id),
                provider_game_id: id,
                external_id: achievement.id.clone(),
                name: achievement.name.value().cloned(),
                description: achievement.description.value().cloned(),
                icon_url: achievement.icon_url.value().map(ToString::to_string),
                locked_icon_url: achievement.locked_icon_url.value().map(ToString::to_string),
                is_secret: achievement.is_secret.value().copied(),
                score: achievement.score.value().cloned(),
                trophy_grade: achievement.trophy_grade.value().copied(),
                category: achievement.category.value().copied(),
                global_unlock_rate: achievement.global_unlock_rate.value().copied(),
                display_order: achievement.display_order.value().copied(),
                removed_at: None,
            })
            .collect();
        let unlocks: Vec<UnlockRecord> = snapshot
            .achievements
            .unlocks
            .iter()
            .filter_map(|unlock| {
                let record = records
                    .iter()
                    .find(|record| record.external_id == unlock.achievement)?;
                Some(UnlockRecord {
                    achievement_id: record.id,
                    variant: unlock.variant,
                    unlocked_at: unlock.unlocked_at.value().copied(),
                })
            })
            .collect();

        let count = |variant: UnlockVariant| {
            unlocks
                .iter()
                .filter(|unlock| unlock.variant == variant)
                .count() as u32
        };
        // Like the database: a playtime or last play time no longer reported is kept.
        let before = existing.map(|index| rows[index].2);
        let progress = GameProgressRecord {
            gaming_account_id: snapshot.account_id,
            provider_game_id: id,
            achievements_total: records.len() as u32,
            unlocked: count(UnlockVariant::Standard),
            hardcore_unlocked: count(UnlockVariant::Hardcore),
            playtime_minutes: snapshot
                .game
                .playtime_minutes
                .value()
                .copied()
                .or(before.and_then(|before| before.playtime_minutes)),
            last_played_at: snapshot
                .game
                .last_played_at
                .value()
                .copied()
                .or(before.and_then(|before| before.last_played_at)),
            completion_award: snapshot.game.completion_award.value().copied(),
            synced_at: Some(snapshot.synced_at),
        };
        let stored = StoredSnapshot {
            provider_game_id: id,
            achievements_upserted: progress.achievements_total,
            achievements_removed: 0,
            unlocks_recorded: unlocks.len() as u32,
            unlocks_revoked: 0,
        };
        details.insert(id, records);
        self.unlocks
            .lock()
            .unwrap()
            .insert((snapshot.account_id, id), unlocks);
        match existing {
            Some(index) => rows[index] = (snapshot.account_id, game, progress),
            None => rows.push((snapshot.account_id, game, progress)),
        }
        Ok(stored)
    }

    async fn library(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Vec<(ProviderGame, GameProgressRecord)>, RepositoryError> {
        Ok(self
            .games
            .lock()
            .unwrap()
            .iter()
            .filter(|(account, _, _)| *account == account_id)
            .map(|(_, game, progress)| (game.clone(), *progress))
            .collect())
    }

    async fn game_achievements(
        &self,
        account_id: GamingAccountId,
        provider_game_id: ProviderGameId,
    ) -> Result<(Vec<AchievementRecord>, Vec<UnlockRecord>), RepositoryError> {
        let achievements = self
            .details
            .lock()
            .unwrap()
            .get(&provider_game_id)
            .cloned()
            .unwrap_or_default();
        let unlocks = self
            .unlocks
            .lock()
            .unwrap()
            .get(&(account_id, provider_game_id))
            .cloned()
            .unwrap_or_default();
        Ok((achievements, unlocks))
    }

    async fn recent_unlocks(
        &self,
        _: &[GamingAccountId],
        _: u32,
    ) -> Result<Vec<RecentUnlockRecord>, RepositoryError> {
        Ok(Vec::new())
    }
}

/// Synchronization history.
#[derive(Debug, Default)]
pub struct InMemorySyncRuns(pub Mutex<Vec<SyncRun>>);

#[async_trait]
impl SyncRunRepository for InMemorySyncRuns {
    async fn start(&self, run: &SyncRun) -> Result<(), RepositoryError> {
        let mut runs = self.0.lock().unwrap();
        if runs.iter().any(|other| {
            other.gaming_account_id == run.gaming_account_id && other.status == SyncStatus::Running
        }) {
            return Err(RepositoryError::Conflict("uq_sync_runs_one_running".into()));
        }
        runs.push(run.clone());
        Ok(())
    }

    async fn finish(&self, run: &SyncRun) -> Result<(), RepositoryError> {
        let mut runs = self.0.lock().unwrap();
        let stored = runs
            .iter_mut()
            .find(|stored| stored.id == run.id && stored.status == SyncStatus::Running)
            .ok_or(RepositoryError::NotFound)?;
        *stored = run.clone();
        Ok(())
    }

    async fn recent(
        &self,
        account_id: GamingAccountId,
        limit: u32,
    ) -> Result<Vec<SyncRun>, RepositoryError> {
        let mut runs: Vec<_> = self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|run| run.gaming_account_id == account_id)
            .cloned()
            .collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.started_at));
        runs.truncate(limit as usize);
        Ok(runs)
    }

    async fn abandon_running(
        &self,
        account_id: GamingAccountId,
        now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        let mut count = 0;
        for run in self.0.lock().unwrap().iter_mut() {
            if run.gaming_account_id == account_id && run.status == SyncStatus::Running {
                let failure = SyncFailure {
                    kind: "interrupted".into(),
                    message: "the synchronization stopped before it finished".into(),
                };
                run.finish(
                    SyncStatus::Failed,
                    run.stats,
                    Some(failure),
                    now.max(run.started_at),
                )
                .expect("a running run can fail");
                count += 1;
            }
        }
        Ok(count)
    }

    async fn latest_full(
        &self,
        account_id: GamingAccountId,
    ) -> Result<Option<DateTime<Utc>>, RepositoryError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|run| {
                run.gaming_account_id == account_id
                    && run.mode == SyncMode::Full
                    && matches!(run.status, SyncStatus::Succeeded | SyncStatus::Partial)
            })
            .map(|run| run.started_at)
            .max())
    }
}

/// The sync queue, with each running job's lease. `enqueue_due` only records its calls.
#[derive(Debug, Default)]
pub struct InMemorySyncJobs {
    pub jobs: Mutex<Vec<(SyncJob, Option<DateTime<Utc>>)>>,
    pub due_calls: Mutex<Vec<(ProviderId, DateTime<Utc>)>>,
}

impl InMemorySyncJobs {
    pub fn all(&self) -> Vec<SyncJob> {
        self.jobs
            .lock()
            .unwrap()
            .iter()
            .map(|(job, _)| job.clone())
            .collect()
    }
}

#[async_trait]
impl SyncJobRepository for InMemorySyncJobs {
    async fn enqueue(
        &self,
        account_id: GamingAccountId,
        trigger: SyncTrigger,
        run_after: DateTime<Utc>,
        _now: DateTime<Utc>,
    ) -> Result<SyncJob, RepositoryError> {
        let mut jobs = self.jobs.lock().unwrap();
        if let Some((job, _)) = jobs
            .iter_mut()
            .find(|(job, _)| job.account_id == account_id)
        {
            if job.status == SyncJobStatus::Queued {
                job.run_after = job.run_after.min(run_after);
                if trigger == SyncTrigger::Manual {
                    job.trigger = SyncTrigger::Manual;
                }
            }
            return Ok(job.clone());
        }
        let job = SyncJob {
            id: SyncJobId::new(),
            account_id,
            trigger,
            status: SyncJobStatus::Queued,
            attempts: 0,
            run_after,
            last_error: None,
        };
        jobs.push((job.clone(), None));
        Ok(job)
    }

    async fn enqueue_due(
        &self,
        provider: &ProviderId,
        cutoff: DateTime<Utc>,
        _now: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        self.due_calls
            .lock()
            .unwrap()
            .push((provider.clone(), cutoff));
        Ok(0)
    }

    async fn claim(
        &self,
        now: DateTime<Utc>,
        lease_until: DateTime<Utc>,
    ) -> Result<Option<SyncJob>, RepositoryError> {
        let mut jobs = self.jobs.lock().unwrap();
        let next = jobs
            .iter_mut()
            .filter(|(job, lease)| match job.status {
                SyncJobStatus::Queued => job.run_after <= now,
                SyncJobStatus::Running => lease.is_some_and(|lease| lease < now),
            })
            .min_by_key(|(job, _)| job.run_after);
        Ok(next.map(|(job, lease)| {
            job.status = SyncJobStatus::Running;
            job.attempts += 1;
            *lease = Some(lease_until);
            job.clone()
        }))
    }

    async fn extend_lease(
        &self,
        id: SyncJobId,
        lease_until: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        for (job, lease) in self.jobs.lock().unwrap().iter_mut() {
            if job.id == id && job.status == SyncJobStatus::Running {
                *lease = Some(lease_until);
            }
        }
        Ok(())
    }

    async fn reschedule(
        &self,
        id: SyncJobId,
        run_after: DateTime<Utc>,
        error: &str,
        _now: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        for (job, lease) in self.jobs.lock().unwrap().iter_mut() {
            if job.id == id {
                job.status = SyncJobStatus::Queued;
                job.run_after = run_after;
                job.last_error = Some(error.to_owned());
                *lease = None;
            }
        }
        Ok(())
    }

    async fn complete(&self, id: SyncJobId) -> Result<(), RepositoryError> {
        self.jobs.lock().unwrap().retain(|(job, _)| job.id != id);
        Ok(())
    }

    async fn for_accounts(
        &self,
        accounts: &[GamingAccountId],
    ) -> Result<Vec<SyncJob>, RepositoryError> {
        Ok(self
            .all()
            .into_iter()
            .filter(|job| accounts.contains(&job.account_id))
            .collect())
    }
}
