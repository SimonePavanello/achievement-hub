//! Linking gaming accounts through the provider's own sign-in (OpenID, OAuth).
//!
//! 1. [`LinkingService::begin`] stores a [`LinkAttempt`] bound to the user, with the hash of a
//!    random single-use `state`, and returns the provider's sign-in URL.
//! 2. The provider sends the browser back to `<AH_PUBLIC_URL>/accounts/link/<provider>/callback`.
//! 3. [`LinkingService::complete`] takes the attempt (once, by the same user, before it expires),
//!    lets the adapter verify the provider's answer, and links the account.
//!
//! An answer meant for another user, another request or an expired one is refused, so nobody can
//! slip their own gaming account into someone else's profile.

use std::sync::Arc;
use std::time::Duration;

use ah_domain::{
    AccountStatus, AuditAction, AuditEvent, GamingAccount, LinkAttemptId, ProviderId, User,
};
use ah_provider_sdk::model::{LinkChallenge, LinkRequest, LinkResponse, LinkedAccount};
use ah_provider_sdk::{AuthMethod, IntegrationStatus, ProviderDescriptor, ProviderError};
use chrono::{DateTime, TimeDelta, Utc};
use secrecy::ExposeSecret;
use url::Url;

use crate::auth::{ClientInfo, SessionTokens};
use crate::persistence::{
    AuditLog, GamingAccountRepository, LinkAttempt, LinkAttemptRepository, RepositoryError,
};
use crate::provider_config::{ProviderConfigError, ProviderSettingsService, ProviderSetup};
use crate::providers::ProviderRegistry;
use crate::rate_limit::{RateDecision, RateLimiter};
use crate::secrets::CredentialVault;

/// Instance setting with the public URL of the web UI, needed for redirect-based linking.
pub const PUBLIC_URL_SETTING: &str = "AH_PUBLIC_URL";

/// How long a user has to sign in on the provider.
pub const LINK_ATTEMPT_LIFETIME: TimeDelta = TimeDelta::minutes(10);

/// Why linking failed. Messages are safe to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("unknown provider")]
    UnknownProvider,
    #[error("{0}")]
    NotLinkable(String),
    #[error("too many link attempts, try again later")]
    Throttled { retry_after: Duration },
    #[error("the link request is unknown, expired or already used; start again")]
    InvalidState,
    #[error("the provider did not confirm the account")]
    Rejected,
    #[error("the provider is unavailable; try again later")]
    ProviderUnavailable { retry_after: Option<Duration> },
    #[error("the account's credential could not be stored")]
    Credential,
    #[error(transparent)]
    Repository(RepositoryError),
}

impl From<RepositoryError> for LinkError {
    fn from(error: RepositoryError) -> Self {
        Self::Repository(error)
    }
}

impl From<ProviderConfigError> for LinkError {
    fn from(error: ProviderConfigError) -> Self {
        match error {
            ProviderConfigError::UnknownProvider(_) => Self::UnknownProvider,
            ProviderConfigError::Repository(error) => Self::Repository(error),
            other => Self::NotLinkable(other.to_string()),
        }
    }
}

/// Whether accounts of a provider can be linked on this instance, and what is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkAvailability {
    pub linkable: bool,
    /// Missing instance settings by name, including `AH_PUBLIC_URL` when the provider redirects.
    pub missing_settings: Vec<String>,
    /// Why linking is not possible, when it is not.
    pub reason: Option<String>,
}

/// A linked account and whether this request created it (or refreshed an existing link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkOutcome {
    pub account: GamingAccount,
    pub created: bool,
}

/// Links gaming accounts to AchievementHub users.
pub struct LinkingService {
    registry: Arc<ProviderRegistry>,
    settings: Arc<ProviderSettingsService>,
    accounts: Arc<dyn GamingAccountRepository>,
    attempts: Arc<dyn LinkAttemptRepository>,
    vault: Arc<CredentialVault>,
    tokens: Arc<dyn SessionTokens>,
    audit: Arc<dyn AuditLog>,
    /// Public URL of the web UI, ending with `/`.
    public_url: Option<Url>,
    begin_per_user: RateLimiter,
}

impl LinkingService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
        accounts: Arc<dyn GamingAccountRepository>,
        attempts: Arc<dyn LinkAttemptRepository>,
        vault: Arc<CredentialVault>,
        tokens: Arc<dyn SessionTokens>,
        audit: Arc<dyn AuditLog>,
        public_url: Option<Url>,
    ) -> Self {
        Self {
            registry,
            settings,
            accounts,
            attempts,
            vault,
            tokens,
            audit,
            public_url: public_url.map(|mut url| {
                if !url.path().ends_with('/') {
                    let path = format!("{}/", url.path());
                    url.set_path(&path);
                }
                url
            }),
            // 20 sign-in round trips per hour per user.
            begin_per_user: RateLimiter::new(20, Duration::from_secs(60 * 60)),
        }
    }

    async fn record(&self, event: AuditEvent) {
        if let Err(error) = self.audit.record(&event).await {
            tracing::error!(error = %error, action = event.action.as_str(), "could not write the audit log");
        }
    }

    async fn record_failure(
        &self,
        user: &User,
        provider: &ProviderId,
        reason: &str,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) {
        self.record(
            AuditEvent::new(AuditAction::GamingAccountLinkFailed, now)
                .with_actor(user.id)
                .with_client(client.ip.clone(), client.user_agent.clone())
                .with_metadata("provider", provider.as_str())
                .with_metadata("reason", reason),
        )
        .await;
    }

    /// Whether `descriptor`'s accounts can be linked, given its setup on this instance.
    pub fn availability(
        &self,
        descriptor: &ProviderDescriptor,
        setup: &ProviderSetup,
    ) -> LinkAvailability {
        let mut missing_settings = setup.missing_settings.clone();
        let redirects = descriptor
            .auth_methods
            .iter()
            .any(|method| matches!(method, AuthMethod::OpenId2 | AuthMethod::OAuth2));
        if redirects && self.public_url.is_none() {
            missing_settings.push(PUBLIC_URL_SETTING.to_owned());
        }
        // Linking through a form (a public username) is not implemented yet: only providers
        // that send the user to their sign-in page can be linked.
        let integrated = self.registry.adapter(&descriptor.id).is_some()
            && redirects
            && matches!(
                descriptor.status,
                IntegrationStatus::Available | IntegrationStatus::InDevelopment
            );

        let name = &descriptor.display_name;
        let reason = if !integrated {
            Some(format!("{name} accounts cannot be linked yet"))
        } else if !setup.enabled {
            Some(format!("{name} is disabled on this instance"))
        } else if !missing_settings.is_empty() {
            Some(format!(
                "{name} needs the server settings {} on this instance",
                missing_settings.join(", ")
            ))
        } else {
            None
        };
        LinkAvailability {
            linkable: reason.is_none(),
            missing_settings,
            reason,
        }
    }

    fn callback_url(&self, provider: &ProviderId) -> Result<Url, LinkError> {
        self.public_url
            .as_ref()
            .and_then(|base| {
                base.join(&format!("accounts/link/{provider}/callback"))
                    .ok()
            })
            .ok_or_else(|| LinkError::NotLinkable(format!("{PUBLIC_URL_SETTING} is not set")))
    }

    /// Starts linking: returns the provider's sign-in URL for the browser.
    pub async fn begin(
        &self,
        user: &User,
        provider: &ProviderId,
        now: DateTime<Utc>,
    ) -> Result<Url, LinkError> {
        if let RateDecision::Limited { retry_after } =
            self.begin_per_user.check(&user.id.to_string(), now)
        {
            return Err(LinkError::Throttled { retry_after });
        }
        let descriptor = self
            .registry
            .descriptor(provider)
            .ok_or(LinkError::UnknownProvider)?;
        let setup = self.settings.setup(provider).await?;
        let availability = self.availability(descriptor, &setup);
        let adapter = match (self.registry.adapter(provider), availability.reason) {
            (Some(adapter), None) => adapter,
            (_, reason) => {
                return Err(LinkError::NotLinkable(reason.unwrap_or_else(|| {
                    format!("{} accounts cannot be linked yet", descriptor.display_name)
                })));
            }
        };

        if let Err(error) = self.attempts.delete_expired(now).await {
            tracing::warn!(error = %error, "could not delete expired link attempts");
        }
        let callback_url = self.callback_url(provider)?;
        let (state, state_hash) = self.tokens.generate();
        let attempt = LinkAttempt {
            id: LinkAttemptId::new(),
            user_id: user.id,
            provider: provider.clone(),
            callback_url: callback_url.clone(),
            created_at: now,
            expires_at: now + LINK_ATTEMPT_LIFETIME,
        };
        self.attempts.insert(&attempt, &state_hash).await?;

        let request = LinkRequest {
            callback_url,
            state: state.expose_secret().to_owned(),
        };
        match adapter.begin_link(request).await {
            Ok(LinkChallenge::Redirect { url }) => Ok(url),
            Ok(LinkChallenge::Input { .. }) => Err(LinkError::NotLinkable(format!(
                "{} links with a form, which is not supported yet",
                descriptor.display_name
            ))),
            Err(error) => Err(provider_error(error)),
        }
    }

    /// Completes linking with the query the provider sent back to the callback URL.
    pub async fn complete(
        &self,
        user: &User,
        provider: &ProviderId,
        query: Vec<(String, String)>,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<LinkOutcome, LinkError> {
        if self.registry.descriptor(provider).is_none() {
            return Err(LinkError::UnknownProvider);
        }
        let adapter = self.registry.adapter(provider).ok_or_else(|| {
            LinkError::NotLinkable(format!("{provider} accounts cannot be linked yet"))
        })?;

        let state = query
            .iter()
            .find(|(key, _)| key == "state")
            .map(|(_, value)| value.clone())
            .filter(|state| !state.is_empty() && state.len() <= 256);
        let attempt = match state {
            Some(state) => self
                .attempts
                .take(user.id, provider, &self.tokens.hash(&state))
                .await?
                .filter(|attempt| attempt.expires_at > now)
                .map(|attempt| (attempt, state)),
            None => None,
        };
        let Some((attempt, state)) = attempt else {
            self.record_failure(user, provider, "invalid_state", client, now)
                .await;
            return Err(LinkError::InvalidState);
        };

        let response = LinkResponse::Callback {
            request: LinkRequest {
                callback_url: attempt.callback_url,
                state,
            },
            query,
        };
        let linked = match adapter.complete_link(response).await {
            Ok(linked) => linked,
            Err(error) => {
                let reason = match &error {
                    ProviderError::Unauthorized => "rejected",
                    ProviderError::InvalidResponse { .. } => "invalid_response",
                    error if error.is_transient() => "provider_unavailable",
                    _ => "provider_error",
                };
                self.record_failure(user, provider, reason, client, now)
                    .await;
                return Err(provider_error(error));
            }
        };

        let outcome = self.save(user, provider, linked, now).await?;
        self.record(
            AuditEvent::new(AuditAction::GamingAccountLinked, now)
                .with_actor(user.id)
                .with_target("gaming_account", outcome.account.id.to_string())
                .with_client(client.ip.clone(), client.user_agent.clone())
                .with_metadata("provider", provider.as_str())
                .with_metadata("external_id", outcome.account.external_id.as_str())
                .with_metadata("relinked", (!outcome.created).to_string()),
        )
        .await;
        Ok(outcome)
    }

    /// Creates the account, or refreshes it when the user had already linked it.
    async fn save(
        &self,
        user: &User,
        provider: &ProviderId,
        linked: LinkedAccount,
        now: DateTime<Utc>,
    ) -> Result<LinkOutcome, LinkError> {
        let existing = self
            .accounts
            .list_for_user(user.id)
            .await?
            .into_iter()
            .find(|account| {
                &account.provider == provider && account.external_id == linked.external_id
            });

        let profile = |account: &mut GamingAccount| {
            if let Some(name) = linked.display_name.value() {
                account.display_name = Some(name.clone());
            }
            if let Some(url) = linked.avatar_url.value() {
                account.avatar_url = Some(url.to_string());
            }
            if let Some(url) = linked.profile_url.value() {
                account.profile_url = Some(url.to_string());
            }
        };

        let outcome = match existing {
            Some(mut account) => {
                profile(&mut account);
                // Linking again is how a user fixes revoked access.
                if account.status == AccountStatus::NeedsAttention {
                    account.status = AccountStatus::Active;
                }
                self.accounts.update(&account).await?;
                LinkOutcome {
                    account,
                    created: false,
                }
            }
            None => {
                let mut account = GamingAccount::link(
                    user.id,
                    provider.clone(),
                    linked.external_id.clone(),
                    linked.ownership,
                    now,
                );
                profile(&mut account);
                self.accounts.insert(&account).await?;
                LinkOutcome {
                    account,
                    created: true,
                }
            }
        };

        if let Some(credential) = &linked.credential {
            if let Err(error) = self.vault.store(outcome.account.id, credential).await {
                tracing::error!(error = %error, "could not store a gaming account credential");
                return Err(LinkError::Credential);
            }
        }
        Ok(outcome)
    }
}

fn provider_error(error: ProviderError) -> LinkError {
    match error {
        ProviderError::RateLimited { retry_after } => {
            LinkError::ProviderUnavailable { retry_after }
        }
        ProviderError::Unavailable { .. } => LinkError::ProviderUnavailable { retry_after: None },
        ProviderError::NotConfigured(reason) => LinkError::NotLinkable(reason),
        ProviderError::Unauthorized
        | ProviderError::InvalidResponse { .. }
        | ProviderError::PrivateProfile
        | ProviderError::NotFound
        | ProviderError::Unsupported(_) => LinkError::Rejected,
    }
}

#[cfg(test)]
mod tests {
    use ah_domain::{AccountOwnership, EmailAddress, Field};
    use ah_provider_sdk::model::{
        AccountContext, GameAchievementsSnapshot, ProviderGameRef, ProviderGameSummary,
        ProviderHealth, ProviderHealthStatus, ProviderProfile,
    };
    use ah_provider_sdk::{Capability, GamingProvider};
    use async_trait::async_trait;
    use chrono::TimeZone;

    use super::*;
    use crate::persistence::{
        GamingAccountRepository, ProviderConfigOverrides, ProviderConfigRepository,
    };
    use crate::testing::{
        InMemoryAccounts, InMemoryAuditLog, InMemoryLinkAttempts, InMemoryProviderConfig,
        SequentialTokens, StaticInstanceSettings, UnconfiguredCipher,
    };

    /// An OpenID-like provider: the browser comes back with `account` and `signature`.
    struct FakeProvider(ProviderDescriptor);

    fn steam_like() -> ProviderDescriptor {
        ProviderDescriptor::new(
            ProviderId::new("steam").unwrap(),
            "Steam",
            IntegrationStatus::InDevelopment,
            "Test provider.",
        )
        .with_auth_methods([AuthMethod::OpenId2])
        .with_capabilities([
            Capability::Profile,
            Capability::Library,
            Capability::AchievementSchema,
            Capability::AchievementProgress,
        ])
        .with_secret_setting("STEAM_WEB_API_KEY", "Test key.")
    }

    fn planned() -> ProviderDescriptor {
        ProviderDescriptor::new(
            ProviderId::new("retroachievements").unwrap(),
            "RetroAchievements",
            IntegrationStatus::Planned,
            "Planned provider.",
        )
        .with_auth_methods([AuthMethod::PublicProfile])
        .with_capabilities([Capability::Profile, Capability::AchievementSchema])
    }

    #[async_trait]
    impl GamingProvider for FakeProvider {
        fn descriptor(&self) -> &ProviderDescriptor {
            &self.0
        }
        async fn health_check(&self) -> ProviderHealth {
            ProviderHealth {
                status: ProviderHealthStatus::Operational,
                detail: None,
                checked_at: Utc::now(),
            }
        }
        async fn begin_link(&self, request: LinkRequest) -> Result<LinkChallenge, ProviderError> {
            let mut url = Url::parse("https://login.example/openid").unwrap();
            url.query_pairs_mut()
                .append_pair("return_to", request.callback_url.as_str())
                .append_pair("state", &request.state);
            Ok(LinkChallenge::Redirect { url })
        }
        async fn complete_link(
            &self,
            response: LinkResponse,
        ) -> Result<LinkedAccount, ProviderError> {
            let LinkResponse::Callback { request, query } = response else {
                return Err(ProviderError::InvalidResponse {
                    reason: "form".into(),
                });
            };
            let param = |name: &str| {
                query
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
            };
            assert_eq!(param("state"), Some(request.state.as_str()));
            match param("signature") {
                Some("ok") => {}
                Some("down") => {
                    return Err(ProviderError::Unavailable {
                        reason: "down".into(),
                    });
                }
                _ => return Err(ProviderError::Unauthorized),
            }
            Ok(LinkedAccount {
                external_id: ah_domain::ExternalAccountId::new(param("account").unwrap()).unwrap(),
                display_name: Field::Available("Player One".into()),
                avatar_url: Field::Unavailable,
                profile_url: Field::Available(Url::parse("https://profiles.example/1").unwrap()),
                ownership: AccountOwnership::Verified,
                credential: None,
            })
        }
        async fn fetch_profile(
            &self,
            _: &AccountContext,
        ) -> Result<ProviderProfile, ProviderError> {
            Err(ProviderError::NotFound)
        }
        async fn fetch_library(
            &self,
            _: &AccountContext,
        ) -> Result<Vec<ProviderGameSummary>, ProviderError> {
            Err(ProviderError::NotFound)
        }
        async fn fetch_game_achievements(
            &self,
            _: &AccountContext,
            _: &ProviderGameRef,
        ) -> Result<GameAchievementsSnapshot, ProviderError> {
            Err(ProviderError::NotFound)
        }
    }

    struct Harness {
        service: LinkingService,
        accounts: Arc<InMemoryAccounts>,
        attempts: Arc<InMemoryLinkAttempts>,
        audit: Arc<InMemoryAuditLog>,
        config: Arc<InMemoryProviderConfig>,
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
    }

    fn harness(public_url: Option<&str>) -> Harness {
        let registry = Arc::new(
            ProviderRegistry::builder()
                .adapter(Arc::new(FakeProvider(steam_like())))
                .descriptor(planned())
                .build()
                .unwrap(),
        );
        let config = Arc::new(InMemoryProviderConfig::default());
        let settings = Arc::new(ProviderSettingsService::new(
            registry.clone(),
            config.clone(),
            Arc::new(StaticInstanceSettings::with("STEAM_WEB_API_KEY", "key")),
        ));
        let accounts = Arc::new(InMemoryAccounts::default());
        let attempts = Arc::new(InMemoryLinkAttempts::default());
        let audit = Arc::new(InMemoryAuditLog::default());
        let service = LinkingService::new(
            registry.clone(),
            settings.clone(),
            accounts.clone(),
            attempts.clone(),
            Arc::new(CredentialVault::new(
                Arc::new(UnconfiguredCipher),
                accounts.clone(),
            )),
            Arc::new(SequentialTokens::default()),
            audit.clone(),
            public_url.map(|url| Url::parse(url).unwrap()),
        );
        Harness {
            service,
            accounts,
            attempts,
            audit,
            config,
            registry,
            settings,
        }
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 12, 12, 0, 0).unwrap()
    }

    fn user(name: &str) -> User {
        User::new(
            EmailAddress::new(format!("{name}@example.org")).unwrap(),
            name,
            now(),
        )
        .unwrap()
    }

    fn steam_id() -> ProviderId {
        ProviderId::new("steam").unwrap()
    }

    fn callback(state: &str, signature: &str) -> Vec<(String, String)> {
        vec![
            ("state".into(), state.into()),
            ("account".into(), "76561198000000042".into()),
            ("signature".into(), signature.into()),
        ]
    }

    async fn availability(h: &Harness, provider: &str) -> LinkAvailability {
        let id = ProviderId::new(provider).unwrap();
        let setup = h.settings.setup(&id).await.unwrap();
        h.service
            .availability(h.registry.descriptor(&id).unwrap(), &setup)
    }

    #[tokio::test]
    async fn reports_whether_accounts_can_be_linked() {
        let h = harness(Some("http://localhost:3000"));
        let steam = availability(&h, "steam").await;
        assert!(steam.linkable, "{steam:?}");
        let planned = availability(&h, "retroachievements").await;
        assert!(!planned.linkable);
        assert_eq!(
            planned.reason.as_deref(),
            Some("RetroAchievements accounts cannot be linked yet")
        );

        let without_url = harness(None);
        let steam = availability(&without_url, "steam").await;
        assert!(!steam.linkable);
        assert_eq!(steam.missing_settings, vec!["AH_PUBLIC_URL"]);

        h.config
            .upsert(&ProviderConfigOverrides {
                provider: steam_id(),
                enabled: false,
                sync_interval: None,
                rate_limit: None,
            })
            .await
            .unwrap();
        let disabled = availability(&h, "steam").await;
        assert_eq!(
            disabled.reason.as_deref(),
            Some("Steam is disabled on this instance")
        );
    }

    #[tokio::test]
    async fn begins_with_a_single_use_attempt_bound_to_the_user() {
        let h = harness(Some("https://hub.example.org/achievements"));
        let url = h
            .service
            .begin(&user("alice"), &steam_id(), now())
            .await
            .unwrap();
        let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            params["return_to"],
            "https://hub.example.org/achievements/accounts/link/steam/callback"
        );
        assert_eq!(params["state"], "token-0");

        let attempts = h.attempts.0.lock().unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(
            attempts[0].1,
            b"h(token-0)".to_vec(),
            "only the hash is stored"
        );
        assert_eq!(attempts[0].0.expires_at, now() + LINK_ATTEMPT_LIFETIME);
    }

    #[tokio::test]
    async fn links_the_account_once() {
        let h = harness(Some("http://localhost:3000"));
        let alice = user("alice");
        h.service.begin(&alice, &steam_id(), now()).await.unwrap();

        let outcome = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-0", "ok"),
                &ClientInfo::default(),
                now(),
            )
            .await
            .unwrap();
        assert!(outcome.created);
        assert_eq!(outcome.account.user_id, alice.id);
        assert_eq!(outcome.account.external_id.as_str(), "76561198000000042");
        assert_eq!(outcome.account.display_name.as_deref(), Some("Player One"));
        assert_eq!(h.accounts.list_for_user(alice.id).await.unwrap().len(), 1);
        assert_eq!(h.audit.actions(), vec!["gaming_account.linked"]);

        let replay = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-0", "ok"),
                &ClientInfo::default(),
                now(),
            )
            .await;
        assert_eq!(
            replay.unwrap_err(),
            LinkError::InvalidState,
            "an attempt is single use"
        );
    }

    #[tokio::test]
    async fn another_user_cannot_complete_someone_elses_link() {
        let h = harness(Some("http://localhost:3000"));
        let (alice, mallory) = (user("alice"), user("mallory"));
        h.service.begin(&mallory, &steam_id(), now()).await.unwrap();

        // Mallory sends Alice her callback URL, hoping to attach her Steam account to Alice.
        let result = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-0", "ok"),
                &ClientInfo::default(),
                now(),
            )
            .await;
        assert_eq!(result.unwrap_err(), LinkError::InvalidState);
        assert!(h.accounts.list_for_user(alice.id).await.unwrap().is_empty());
        let last = h.audit.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.action, AuditAction::GamingAccountLinkFailed);
        assert_eq!(last.metadata["reason"], "invalid_state");
    }

    #[tokio::test]
    async fn expired_or_rejected_links_fail() {
        let h = harness(Some("http://localhost:3000"));
        let alice = user("alice");
        h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        let late = now() + LINK_ATTEMPT_LIFETIME + TimeDelta::seconds(1);
        let expired = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-0", "ok"),
                &ClientInfo::default(),
                late,
            )
            .await;
        assert_eq!(expired.unwrap_err(), LinkError::InvalidState);

        h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        let rejected = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-1", "forged"),
                &ClientInfo::default(),
                now(),
            )
            .await;
        assert_eq!(rejected.unwrap_err(), LinkError::Rejected);
        let last = h.audit.0.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.metadata["reason"], "rejected");

        h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        let down = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-2", "down"),
                &ClientInfo::default(),
                now(),
            )
            .await;
        assert_eq!(
            down.unwrap_err(),
            LinkError::ProviderUnavailable { retry_after: None }
        );
        assert!(h.accounts.list_for_user(alice.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn linking_again_refreshes_the_existing_account() {
        let h = harness(Some("http://localhost:3000"));
        let alice = user("alice");
        h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        let first = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-0", "ok"),
                &ClientInfo::default(),
                now(),
            )
            .await
            .unwrap();
        let mut stale = first.account.clone();
        stale.status = AccountStatus::NeedsAttention;
        stale.display_name = Some("Old name".into());
        h.accounts.update(&stale).await.unwrap();

        h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        let again = h
            .service
            .complete(
                &alice,
                &steam_id(),
                callback("token-1", "ok"),
                &ClientInfo::default(),
                now(),
            )
            .await
            .unwrap();
        assert!(!again.created);
        assert_eq!(again.account.id, first.account.id);
        assert_eq!(again.account.status, AccountStatus::Active);
        assert_eq!(again.account.display_name.as_deref(), Some("Player One"));
        assert_eq!(h.accounts.list_for_user(alice.id).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn refuses_providers_that_cannot_be_linked_and_floods() {
        let h = harness(Some("http://localhost:3000"));
        let alice = user("alice");
        let planned = h
            .service
            .begin(
                &alice,
                &ProviderId::new("retroachievements").unwrap(),
                now(),
            )
            .await;
        assert!(matches!(planned, Err(LinkError::NotLinkable(_))));
        let unknown = h
            .service
            .begin(&alice, &ProviderId::new("sega").unwrap(), now())
            .await;
        assert_eq!(unknown.unwrap_err(), LinkError::UnknownProvider);

        // The two refused attempts above count too: 20 per hour in all.
        for _ in 0..18 {
            h.service.begin(&alice, &steam_id(), now()).await.unwrap();
        }
        assert!(matches!(
            h.service.begin(&alice, &steam_id(), now()).await,
            Err(LinkError::Throttled { .. })
        ));
    }
}
