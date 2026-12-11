//! AchievementHub accounts: registration, sign-in, sessions and sign-out.
//!
//! * Passwords are hashed with Argon2id (through the [`PasswordHasher`] port) and never stored or
//!   logged in clear text.
//! * Sign-in answers the same way, in about the same time, whether the email exists or not.
//! * Sessions are opaque random tokens; only their hash is stored ([`SessionTokens`]).
//! * Attempts are rate limited per client and per email, and every security-relevant action
//!   is written to the audit log.
//! * The first user of an instance becomes its administrator. After that, registration is
//!   closed unless the operator opens it.

use std::sync::Arc;
use std::time::Duration;

use ah_domain::{
    AuditAction, AuditEvent, EmailAddress, Session, SessionId, SessionPolicy, User, UserError,
    UserRole,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::{ExposeSecret, SecretString};

use crate::persistence::{AuditLog, RepositoryError, SessionRepository, UserRepository};
use crate::rate_limit::{RateDecision, RateLimiter};

/// Shortest accepted password, in characters (no composition rules, as NIST SP 800-63B advises).
pub const MIN_PASSWORD_CHARS: usize = 12;
/// Longest accepted password, in characters (bounds hashing cost).
pub const MAX_PASSWORD_CHARS: usize = 128;

/// Port: password hashing (Argon2id in the infrastructure layer).
#[async_trait]
pub trait PasswordHasher: Send + Sync {
    /// Hashes a password into a self-describing PHC string.
    async fn hash(&self, password: &SecretString) -> Result<String, AuthError>;

    /// Checks a password. With `None` the hasher verifies against an internal dummy hash, so a
    /// sign-in with an unknown email costs as much time as one with a known email.
    async fn verify(&self, password: &SecretString, hash: Option<&str>) -> bool;
}

/// Port: session tokens and their storage hashes.
pub trait SessionTokens: Send + Sync {
    /// A new random token and the hash to store.
    fn generate(&self) -> (SecretString, Vec<u8>);

    /// The storage hash of a token presented by a client.
    fn hash(&self, token: &str) -> Vec<u8>;
}

/// Where a request comes from, for rate limiting and the audit log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientInfo {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

/// A session handed to the client. The token is shown once and never stored.
#[derive(Debug)]
pub struct IssuedSession {
    pub token: SecretString,
    /// When the session ends if it is not used (activity extends it, up to `absolute_expires_at`).
    pub expires_at: DateTime<Utc>,
    /// When the session ends at the latest, whatever the activity.
    pub absolute_expires_at: DateTime<Utc>,
}

/// A request authenticated by a valid session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedUser {
    pub user: User,
    pub session_id: SessionId,
}

/// Why a password is not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PasswordProblem {
    #[error("the password must contain at least 12 characters")]
    TooShort,
    #[error("the password must contain at most 128 characters")]
    TooLong,
    #[error("the password must not be your email address")]
    SameAsEmail,
}

/// Authentication failures. Messages are safe to show: they never reveal whether an email is
/// registered during sign-in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("invalid email address")]
    InvalidEmail,
    #[error("the display name must contain 1 to 64 characters")]
    InvalidDisplayName,
    #[error(transparent)]
    WeakPassword(#[from] PasswordProblem),
    #[error("an account with this email already exists")]
    EmailTaken,
    #[error("registration is closed on this instance")]
    RegistrationClosed,
    #[error("invalid email or password")]
    InvalidCredentials,
    #[error("too many attempts, try again later")]
    Throttled { retry_after: Duration },
    #[error("not signed in or the session has expired")]
    Unauthenticated,
    #[error("the password could not be processed")]
    Hashing,
    #[error(transparent)]
    Repository(RepositoryError),
}

impl From<RepositoryError> for AuthError {
    fn from(error: RepositoryError) -> Self {
        Self::Repository(error)
    }
}

impl From<UserError> for AuthError {
    fn from(error: UserError) -> Self {
        match error {
            UserError::InvalidEmail => Self::InvalidEmail,
            UserError::InvalidDisplayName => Self::InvalidDisplayName,
        }
    }
}

/// Checks the password policy.
pub fn check_password(
    password: &SecretString,
    email: &EmailAddress,
) -> Result<(), PasswordProblem> {
    let password = password.expose_secret();
    let length = password.chars().count();
    if length < MIN_PASSWORD_CHARS {
        return Err(PasswordProblem::TooShort);
    }
    if length > MAX_PASSWORD_CHARS {
        return Err(PasswordProblem::TooLong);
    }
    if password.trim().eq_ignore_ascii_case(email.as_str()) {
        return Err(PasswordProblem::SameAsEmail);
    }
    Ok(())
}

/// Operator settings for accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthSettings {
    /// Allow registration after the first user (`AH_REGISTRATION_OPEN`).
    pub registration_open: bool,
    pub session_policy: SessionPolicy,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            registration_open: false,
            session_policy: SessionPolicy::DEFAULT,
        }
    }
}

/// Whether the instance accepts new accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthStatus {
    /// No user exists yet: the next registration creates the administrator.
    pub setup_required: bool,
    pub registration_open: bool,
}

/// Input of a registration.
#[derive(Debug)]
pub struct Registration {
    pub email: String,
    pub display_name: String,
    pub password: SecretString,
}

/// Accounts and sessions use case.
pub struct AuthService {
    users: Arc<dyn UserRepository>,
    sessions: Arc<dyn SessionRepository>,
    hasher: Arc<dyn PasswordHasher>,
    tokens: Arc<dyn SessionTokens>,
    audit: Arc<dyn AuditLog>,
    settings: AuthSettings,
    login_per_client: RateLimiter,
    login_per_email: RateLimiter,
    register_per_client: RateLimiter,
}

impl AuthService {
    pub fn new(
        users: Arc<dyn UserRepository>,
        sessions: Arc<dyn SessionRepository>,
        hasher: Arc<dyn PasswordHasher>,
        tokens: Arc<dyn SessionTokens>,
        audit: Arc<dyn AuditLog>,
        settings: AuthSettings,
    ) -> Self {
        Self {
            users,
            sessions,
            hasher,
            tokens,
            audit,
            settings,
            // 10 sign-in attempts per minute per client, 5 per 15 minutes per account.
            login_per_client: RateLimiter::new(10, Duration::from_secs(60)),
            login_per_email: RateLimiter::new(5, Duration::from_secs(15 * 60)),
            // 5 registrations per hour per client.
            register_per_client: RateLimiter::new(5, Duration::from_secs(60 * 60)),
        }
    }

    /// The session policy in force.
    pub fn session_policy(&self) -> &SessionPolicy {
        &self.settings.session_policy
    }

    /// Writes an audit event. Failures are logged, never propagated: auditing must not lock
    /// users out when the database hiccups.
    pub async fn record(&self, event: AuditEvent) {
        if let Err(error) = self.audit.record(&event).await {
            tracing::error!(
                error = %error,
                action = event.action.as_str(),
                "could not write the audit log"
            );
        }
    }

    fn client_key(client: &ClientInfo) -> String {
        format!("client:{}", client.ip.as_deref().unwrap_or("unknown"))
    }

    fn throttle(limiter: &RateLimiter, key: &str, now: DateTime<Utc>) -> Result<(), AuthError> {
        match limiter.check(key, now) {
            RateDecision::Allowed => Ok(()),
            RateDecision::Limited { retry_after } => Err(AuthError::Throttled { retry_after }),
        }
    }

    /// Whether the instance accepts new accounts.
    pub async fn status(&self) -> Result<AuthStatus, AuthError> {
        let setup_required = self.users.count().await? == 0;
        Ok(AuthStatus {
            setup_required,
            registration_open: setup_required || self.settings.registration_open,
        })
    }

    async fn issue_session(
        &self,
        user: &User,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<IssuedSession, AuthError> {
        let policy = &self.settings.session_policy;
        let session = Session::start(
            user.id,
            policy,
            now,
            client.ip.clone(),
            client.user_agent.clone(),
        );
        let (token, token_hash) = self.tokens.generate();
        self.sessions.insert(&session, &token_hash).await?;
        Ok(IssuedSession {
            token,
            expires_at: session.ends_at(policy),
            absolute_expires_at: session.expires_at,
        })
    }

    /// Creates an account and signs it in. The first account becomes the administrator.
    pub async fn register(
        &self,
        registration: Registration,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<(User, IssuedSession), AuthError> {
        Self::throttle(&self.register_per_client, &Self::client_key(client), now)?;

        let status = self.status().await?;
        if !status.registration_open {
            return Err(AuthError::RegistrationClosed);
        }

        let email = EmailAddress::new(registration.email)?;
        let mut user = User::new(email, registration.display_name, now)?;
        check_password(&registration.password, &user.email)?;
        if status.setup_required {
            user.role = UserRole::Admin;
        }

        let hash = self.hasher.hash(&registration.password).await?;
        match self.users.insert(&user, Some(&hash)).await {
            Err(RepositoryError::Conflict(_)) => return Err(AuthError::EmailTaken),
            other => other?,
        }

        self.record(
            AuditEvent::new(AuditAction::UserRegistered, now)
                .with_actor(user.id)
                .with_target("user", user.id.to_string())
                .with_client(client.ip.clone(), client.user_agent.clone())
                .with_metadata("role", user.role.as_str()),
        )
        .await;

        let session = self.issue_session(&user, client, now).await?;
        Ok((user, session))
    }

    /// Signs in with email and password.
    pub async fn login(
        &self,
        email: &str,
        password: &SecretString,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<(User, IssuedSession), AuthError> {
        let email_key = format!("email:{}", email.trim().to_lowercase());
        let parsed_email = EmailAddress::new(email).ok();
        // Only well-formed addresses reach the audit log: a password typed into the email field
        // by mistake must not be stored.
        let logged_email = parsed_email.as_ref().map_or_else(
            || "<invalid>".to_owned(),
            |email| email.as_str().to_lowercase(),
        );

        let throttled = Self::throttle(&self.login_per_client, &Self::client_key(client), now)
            .and_then(|()| Self::throttle(&self.login_per_email, &email_key, now));
        if let Err(error) = throttled {
            self.record(
                AuditEvent::new(AuditAction::LoginThrottled, now)
                    .with_client(client.ip.clone(), client.user_agent.clone())
                    .with_metadata("email", logged_email),
            )
            .await;
            return Err(error);
        }

        let found = match &parsed_email {
            Some(email) => self.users.find_for_login(email).await?,
            None => None,
        };
        let (user, hash) = match &found {
            Some((user, hash)) => (Some(user), hash.as_deref()),
            None => (None, None),
        };
        // Always verify, even for unknown emails, so timing does not reveal registered emails.
        let password_ok = self.hasher.verify(password, hash).await && hash.is_some();

        let user = match user {
            Some(user) if password_ok && user.is_active() => user.clone(),
            _ => {
                let mut event = AuditEvent::new(AuditAction::LoginFailed, now)
                    .with_client(client.ip.clone(), client.user_agent.clone())
                    .with_metadata("email", logged_email);
                if let Some(user) = user {
                    event = event
                        .with_target("user", user.id.to_string())
                        .with_metadata(
                            "reason",
                            if user.is_active() {
                                "wrong_password"
                            } else {
                                "disabled"
                            },
                        );
                } else if parsed_email.is_some() {
                    event = event.with_metadata("reason", "unknown_email");
                } else {
                    event = event.with_metadata("reason", "invalid_email");
                }
                self.record(event).await;
                return Err(AuthError::InvalidCredentials);
            }
        };

        self.login_per_email.reset(&email_key);
        let policy = &self.settings.session_policy;
        if let Err(error) = self
            .sessions
            .delete_expired(now, now - policy.idle_timeout)
            .await
        {
            tracing::warn!(error = %error, "could not delete expired sessions");
        }
        let session = self.issue_session(&user, client, now).await?;
        self.record(
            AuditEvent::new(AuditAction::LoginSucceeded, now)
                .with_actor(user.id)
                .with_target("user", user.id.to_string())
                .with_client(client.ip.clone(), client.user_agent.clone()),
        )
        .await;
        Ok((user, session))
    }

    /// Resolves a session token to its user. Expired sessions are deleted.
    pub async fn authenticate(
        &self,
        token: &str,
        now: DateTime<Utc>,
    ) -> Result<AuthenticatedUser, AuthError> {
        if token.is_empty() || token.len() > 256 {
            return Err(AuthError::Unauthenticated);
        }
        let policy = &self.settings.session_policy;
        let session = self
            .sessions
            .find_by_token_hash(&self.tokens.hash(token))
            .await?
            .ok_or(AuthError::Unauthenticated)?;

        if !session.is_valid(policy, now) {
            self.sessions.delete(session.id).await?;
            return Err(AuthError::Unauthenticated);
        }
        let user = self
            .users
            .find_by_id(session.user_id)
            .await?
            .filter(User::is_active)
            .ok_or(AuthError::Unauthenticated)?;
        if session.needs_touch(policy, now) {
            self.sessions.touch(session.id, now).await?;
        }
        Ok(AuthenticatedUser {
            user,
            session_id: session.id,
        })
    }

    /// Ends the session.
    pub async fn logout(
        &self,
        auth: &AuthenticatedUser,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<(), AuthError> {
        match self.sessions.delete(auth.session_id).await {
            Ok(()) | Err(RepositoryError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        self.record(
            AuditEvent::new(AuditAction::LoggedOut, now)
                .with_actor(auth.user.id)
                .with_client(client.ip.clone(), client.user_agent.clone()),
        )
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use chrono::{TimeDelta, TimeZone};

    use super::*;
    use crate::testing::{
        InMemoryAuditLog, InMemorySessions, InMemoryUsers, PlainHasher, SequentialTokens,
    };

    struct Harness {
        service: AuthService,
        users: Arc<InMemoryUsers>,
        sessions: Arc<InMemorySessions>,
        audit: Arc<InMemoryAuditLog>,
        hasher: Arc<PlainHasher>,
    }

    fn harness(registration_open: bool) -> Harness {
        let users = Arc::new(InMemoryUsers::default());
        let sessions = Arc::new(InMemorySessions::default());
        let audit = Arc::new(InMemoryAuditLog::default());
        let hasher = Arc::new(PlainHasher::default());
        let service = AuthService::new(
            users.clone(),
            sessions.clone(),
            hasher.clone(),
            Arc::new(SequentialTokens::default()),
            audit.clone(),
            AuthSettings {
                registration_open,
                session_policy: SessionPolicy::DEFAULT,
            },
        );
        Harness {
            service,
            users,
            sessions,
            audit,
            hasher,
        }
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, 12, 0, 0).unwrap()
    }

    fn client(ip: &str) -> ClientInfo {
        ClientInfo {
            ip: Some(ip.to_owned()),
            user_agent: Some("test".to_owned()),
        }
    }

    fn registration(email: &str, password: &str) -> Registration {
        Registration {
            email: email.to_owned(),
            display_name: "Player".to_owned(),
            password: SecretString::from(password.to_owned()),
        }
    }

    const PASSWORD: &str = "correct horse battery";

    fn actions(audit: &InMemoryAuditLog) -> Vec<&'static str> {
        audit
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.action.as_str())
            .collect()
    }

    #[tokio::test]
    async fn the_first_user_becomes_admin_and_registration_then_closes() {
        let h = harness(false);
        assert_eq!(
            h.service.status().await.unwrap(),
            AuthStatus {
                setup_required: true,
                registration_open: true
            }
        );

        let (admin, session) = h
            .service
            .register(
                registration("admin@example.org", PASSWORD),
                &client("1.1.1.1"),
                now(),
            )
            .await
            .unwrap();
        assert_eq!(admin.role, UserRole::Admin);
        assert_eq!(session.expires_at, now() + TimeDelta::days(7));
        assert_eq!(session.absolute_expires_at, now() + TimeDelta::days(30));
        assert_eq!(
            h.users.0.lock().unwrap()[0].1.as_deref(),
            Some("hashed:correct horse battery")
        );

        assert!(!h.service.status().await.unwrap().registration_open);
        assert_eq!(
            h.service
                .register(
                    registration("second@example.org", PASSWORD),
                    &client("1.1.1.1"),
                    now()
                )
                .await
                .unwrap_err(),
            AuthError::RegistrationClosed
        );
        assert_eq!(actions(&h.audit), vec!["user.registered"]);
    }

    #[tokio::test]
    async fn open_registration_creates_members_and_rejects_duplicates() {
        let h = harness(true);
        h.service
            .register(
                registration("admin@example.org", PASSWORD),
                &client("1.1.1.1"),
                now(),
            )
            .await
            .unwrap();
        let (member, _) = h
            .service
            .register(
                registration("member@example.org", PASSWORD),
                &client("1.1.1.1"),
                now(),
            )
            .await
            .unwrap();
        assert_eq!(member.role, UserRole::Member);
        assert_eq!(
            h.service
                .register(
                    registration("MEMBER@example.org", PASSWORD),
                    &client("1.1.1.1"),
                    now()
                )
                .await
                .unwrap_err(),
            AuthError::EmailTaken
        );
    }

    #[tokio::test]
    async fn rejects_weak_passwords_and_invalid_input() {
        let h = harness(false);
        let attempts = [
            (
                registration("admin@example.org", "short"),
                AuthError::WeakPassword(PasswordProblem::TooShort),
            ),
            (
                registration("admin@example.org", &"x".repeat(129)),
                AuthError::WeakPassword(PasswordProblem::TooLong),
            ),
            (
                registration("long.address@example.org", "long.address@example.org"),
                AuthError::WeakPassword(PasswordProblem::SameAsEmail),
            ),
            (
                registration("not-an-email", PASSWORD),
                AuthError::InvalidEmail,
            ),
        ];
        for (input, expected) in attempts {
            assert_eq!(
                h.service
                    .register(input, &client("1.1.1.1"), now())
                    .await
                    .unwrap_err(),
                expected
            );
        }
        assert_eq!(h.users.0.lock().unwrap().len(), 0);
    }

    async fn registered() -> Harness {
        let h = harness(false);
        h.service
            .register(
                registration("admin@example.org", PASSWORD),
                &client("1.1.1.1"),
                now(),
            )
            .await
            .unwrap();
        h
    }

    #[tokio::test]
    async fn signs_in_with_the_right_password_only() {
        let h = registered().await;
        let password = SecretString::from(PASSWORD.to_owned());
        let (user, session) = h
            .service
            .login("Admin@Example.org", &password, &client("2.2.2.2"), now())
            .await
            .unwrap();
        assert_eq!(user.email.as_str(), "admin@example.org");
        let authenticated = h
            .service
            .authenticate(session.token.expose_secret(), now())
            .await
            .unwrap();
        assert_eq!(authenticated.user.id, user.id);

        let wrong = SecretString::from("wrong password!!".to_owned());
        assert_eq!(
            h.service
                .login("admin@example.org", &wrong, &client("2.2.2.2"), now())
                .await
                .unwrap_err(),
            AuthError::InvalidCredentials
        );
        let last = h.audit.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.action, AuditAction::LoginFailed);
        assert_eq!(last.metadata["reason"], "wrong_password");
        assert!(
            !format!("{last:?}").contains("wrong password!!"),
            "no secrets in the audit log"
        );
    }

    #[tokio::test]
    async fn unknown_emails_cost_a_verification_and_get_the_same_answer() {
        let h = registered().await;
        let password = SecretString::from(PASSWORD.to_owned());
        assert_eq!(
            h.service
                .login("nobody@example.org", &password, &client("2.2.2.2"), now())
                .await
                .unwrap_err(),
            AuthError::InvalidCredentials
        );
        assert_eq!(h.hasher.blind_verifications.load(Ordering::SeqCst), 1);
        let last = h.audit.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.metadata["reason"], "unknown_email");
    }

    #[tokio::test]
    async fn a_password_typed_as_email_never_reaches_the_audit_log() {
        let h = registered().await;
        let password = SecretString::from(PASSWORD.to_owned());
        let result = h
            .service
            .login("my secret passphrase", &password, &client("2.2.2.2"), now())
            .await;
        assert_eq!(result.unwrap_err(), AuthError::InvalidCredentials);
        let last = h.audit.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.metadata["email"], "<invalid>");
        assert_eq!(last.metadata["reason"], "invalid_email");
        assert!(!format!("{last:?}").contains("my secret passphrase"));
    }

    #[tokio::test]
    async fn disabled_users_cannot_sign_in() {
        let h = registered().await;
        h.users.0.lock().unwrap()[0].0.disabled_at = Some(now());
        let password = SecretString::from(PASSWORD.to_owned());
        assert_eq!(
            h.service
                .login("admin@example.org", &password, &client("2.2.2.2"), now())
                .await
                .unwrap_err(),
            AuthError::InvalidCredentials
        );
    }

    #[tokio::test]
    async fn throttles_password_guessing_per_account() {
        let h = registered().await;
        let wrong = SecretString::from("wrong password!!".to_owned());
        for attempt in 0..5 {
            let ip = format!("10.0.0.{attempt}");
            assert_eq!(
                h.service
                    .login("admin@example.org", &wrong, &client(&ip), now())
                    .await
                    .unwrap_err(),
                AuthError::InvalidCredentials
            );
        }
        let right = SecretString::from(PASSWORD.to_owned());
        assert!(matches!(
            h.service
                .login("admin@example.org", &right, &client("10.0.0.9"), now())
                .await,
            Err(AuthError::Throttled { .. })
        ));
        assert_eq!(
            h.audit.0.lock().unwrap().last().unwrap().action,
            AuditAction::LoginThrottled
        );
        // The allowance comes back over time.
        assert!(
            h.service
                .login(
                    "admin@example.org",
                    &right,
                    &client("10.0.0.9"),
                    now() + TimeDelta::minutes(4)
                )
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn idle_sessions_expire_and_activity_is_recorded() {
        let h = registered().await;
        let password = SecretString::from(PASSWORD.to_owned());
        let (_, session) = h
            .service
            .login("admin@example.org", &password, &client("2.2.2.2"), now())
            .await
            .unwrap();
        let token = session.token.expose_secret().to_owned();

        let later = now() + TimeDelta::days(6);
        h.service.authenticate(&token, later).await.unwrap();
        let touched = h
            .sessions
            .0
            .lock()
            .unwrap()
            .values()
            .any(|session| session.last_seen_at == later);
        assert!(touched, "activity extends the idle window");

        let too_late = later + TimeDelta::days(8);
        assert_eq!(
            h.service.authenticate(&token, too_late).await.unwrap_err(),
            AuthError::Unauthenticated
        );
        assert_eq!(
            h.service.authenticate(&token, later).await.unwrap_err(),
            AuthError::Unauthenticated,
            "the expired session was deleted"
        );
        assert_eq!(
            h.service.authenticate("forged", now()).await.unwrap_err(),
            AuthError::Unauthenticated
        );
    }

    #[tokio::test]
    async fn logout_ends_the_session() {
        let h = registered().await;
        let password = SecretString::from(PASSWORD.to_owned());
        let (_, session) = h
            .service
            .login("admin@example.org", &password, &client("2.2.2.2"), now())
            .await
            .unwrap();
        let token = session.token.expose_secret().to_owned();
        let auth = h.service.authenticate(&token, now()).await.unwrap();

        h.service
            .logout(&auth, &client("2.2.2.2"), now())
            .await
            .unwrap();

        assert_eq!(
            h.service.authenticate(&token, now()).await.unwrap_err(),
            AuthError::Unauthenticated
        );
        assert_eq!(
            h.audit.0.lock().unwrap().last().unwrap().action,
            AuditAction::LoggedOut
        );
    }
}
