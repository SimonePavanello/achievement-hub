//! Linking gaming accounts, through the provider's own sign-in (OpenID, OAuth) or with a form.
//!
//! Providers with a sign-in page:
//!
//! 1. [`LinkingService::begin`] stores a [`LinkAttempt`] bound to the user, with the hash of a
//!    random single-use `state`, and returns the provider's sign-in URL.
//! 2. The provider sends the browser back to `<AH_PUBLIC_URL>/accounts/link/<provider>/callback`.
//! 3. [`LinkingService::complete`] takes the attempt (once, by the same user, before it expires),
//!    lets the adapter verify the provider's answer, and links the account.
//!
//! An answer meant for another user, another request or an expired one is refused, so nobody can
//! slip their own gaming account into someone else's profile.
//!
//! Providers linked with a form (a public username, an optional own API key) declare its inputs
//! in their descriptor. [`LinkingService::link_with_form`] passes the declared values to the
//! adapter, which looks the account up; such accounts are public profiles, not verified ones.
//! Secret values are stored only encrypted, so they are accepted only when the instance has an
//! encryption key.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ah_domain::{
    AccountStatus, AuditAction, AuditEvent, GamingAccount, LinkAttemptId, ProviderId, User,
};
use ah_provider_sdk::model::{LinkChallenge, LinkField, LinkRequest, LinkResponse, LinkedAccount};
use ah_provider_sdk::{GamingProvider, IntegrationStatus, ProviderDescriptor, ProviderError};
use chrono::{DateTime, TimeDelta, Utc};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::auth::{ClientInfo, SessionTokens};
use crate::persistence::{
    AuditLog, GamingAccountRepository, LinkAttempt, LinkAttemptRepository, RepositoryError,
};
use crate::provider_config::{ProviderConfigError, ProviderSettingsService, ProviderSetup};
use crate::providers::ProviderRegistry;
use crate::rate_limit::{RateDecision, RateLimiter};
use crate::secrets::{CredentialVault, ENCRYPTION_KEY_SETTING};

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
    #[error("{field} {reason}")]
    InvalidInput { field: String, reason: String },
    #[error("the provider has no account with these details")]
    AccountNotFound,
    #[error("the provider rejected the key")]
    CredentialRejected,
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
    /// Missing instance settings by name, including `AH_PUBLIC_URL` when the provider redirects
    /// and `AH_ENCRYPTION_KEY` when its link form requires a secret.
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

    async fn record_linked(
        &self,
        user: &User,
        provider: &ProviderId,
        outcome: &LinkOutcome,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) {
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
    }

    /// Whether `descriptor`'s accounts can be linked, given its setup on this instance.
    pub fn availability(
        &self,
        descriptor: &ProviderDescriptor,
        setup: &ProviderSetup,
    ) -> LinkAvailability {
        let mut missing_settings = setup.missing_settings.clone();
        let redirects = descriptor.links_by_redirect();
        if redirects && self.public_url.is_none() {
            missing_settings.push(PUBLIC_URL_SETTING.to_owned());
        }
        let needs_vault = descriptor
            .link_form
            .iter()
            .any(|field| field.secret && field.required);
        if needs_vault && !self.vault.can_store() {
            missing_settings.push(ENCRYPTION_KEY_SETTING.to_owned());
        }
        let integrated = self.registry.adapter(&descriptor.id).is_some()
            && (redirects || !descriptor.link_form.is_empty())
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

    /// The inputs of `descriptor`'s link form on this instance; empty for providers with a
    /// sign-in page. Optional secret inputs are left out when the instance cannot encrypt them.
    pub fn link_form(&self, descriptor: &ProviderDescriptor) -> Vec<LinkField> {
        let can_store = self.vault.can_store();
        descriptor
            .link_form
            .iter()
            .filter(|field| can_store || !field.secret)
            .cloned()
            .collect()
    }

    /// The adapter of `provider`, if its accounts can be linked now.
    async fn linkable_adapter(
        &self,
        user: &User,
        provider: &ProviderId,
        now: DateTime<Utc>,
    ) -> Result<(&ProviderDescriptor, Arc<dyn GamingProvider>), LinkError> {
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
        match (self.registry.adapter(provider), availability.reason) {
            (Some(adapter), None) => Ok((descriptor, adapter)),
            (_, reason) => Err(LinkError::NotLinkable(reason.unwrap_or_else(|| {
                format!("{} accounts cannot be linked yet", descriptor.display_name)
            }))),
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

    /// Starts linking a provider with a sign-in page: returns its URL for the browser.
    pub async fn begin(
        &self,
        user: &User,
        provider: &ProviderId,
        now: DateTime<Utc>,
    ) -> Result<Url, LinkError> {
        let (descriptor, adapter) = self.linkable_adapter(user, provider, now).await?;
        if !descriptor.links_by_redirect() {
            return Err(LinkError::NotLinkable(format!(
                "{} accounts are linked with a form, not a sign-in page",
                descriptor.display_name
            )));
        }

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
                self.record_failure(user, provider, failure_reason(&error), client, now)
                    .await;
                return Err(provider_error(error));
            }
        };

        let outcome = self.save(user, provider, linked, now).await?;
        self.record_linked(user, provider, &outcome, client, now)
            .await;
        Ok(outcome)
    }

    /// Links an account of a provider linked with a form, from the values of its inputs.
    /// Empty values count as absent. Links the account, or refreshes it when the user had
    /// already linked it; its stored key is then replaced, or removed when none is given.
    pub async fn link_with_form(
        &self,
        user: &User,
        provider: &ProviderId,
        values: BTreeMap<String, SecretString>,
        client: &ClientInfo,
        now: DateTime<Utc>,
    ) -> Result<LinkOutcome, LinkError> {
        let (descriptor, adapter) = self.linkable_adapter(user, provider, now).await?;
        if descriptor.link_form.is_empty() {
            return Err(LinkError::NotLinkable(format!(
                "{} accounts are linked through its sign-in page, not a form",
                descriptor.display_name
            )));
        }
        let values = self.form_values(descriptor, values)?;

        let linked = match adapter.complete_link(LinkResponse::Input { values }).await {
            Ok(linked) => linked,
            Err(error) => {
                let (reason, error) = match error {
                    ProviderError::NotFound => ("not_found", LinkError::AccountNotFound),
                    ProviderError::Unauthorized => {
                        ("credential_rejected", LinkError::CredentialRejected)
                    }
                    error => (failure_reason(&error), provider_error(error)),
                };
                self.record_failure(user, provider, reason, client, now)
                    .await;
                return Err(error);
            }
        };

        let outcome = self.save(user, provider, linked, now).await?;
        self.record_linked(user, provider, &outcome, client, now)
            .await;
        Ok(outcome)
    }

    /// The submitted values the adapter may see: declared inputs only, empty ones dropped,
    /// required ones present.
    fn form_values(
        &self,
        descriptor: &ProviderDescriptor,
        mut values: BTreeMap<String, SecretString>,
    ) -> Result<BTreeMap<String, SecretString>, LinkError> {
        values.retain(|_, value| !value.expose_secret().trim().is_empty());
        let form = self.link_form(descriptor);
        for name in values.keys() {
            if form.iter().any(|field| &field.name == name) {
                continue;
            }
            if let Some(field) = descriptor
                .link_form
                .iter()
                .find(|field| &field.name == name)
            {
                return Err(LinkError::NotLinkable(format!(
                    "{} cannot be stored on this instance: {ENCRYPTION_KEY_SETTING} is not set",
                    field.label
                )));
            }
            return Err(LinkError::InvalidInput {
                field: name.clone(),
                reason: "is not part of the link form".into(),
            });
        }
        if let Some(field) = form
            .iter()
            .find(|field| field.required && !values.contains_key(&field.name))
        {
            return Err(LinkError::InvalidInput {
                field: field.name.clone(),
                reason: "is required".into(),
            });
        }
        Ok(values)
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

        // The stored credential is always the one of the latest link: linking again without a
        // key goes back to the instance's.
        let stored = match &linked.credential {
            Some(credential) => self.vault.store(outcome.account.id, credential).await,
            None if !outcome.created => self.vault.clear(outcome.account.id).await,
            None => Ok(()),
        };
        if let Err(error) = stored {
            tracing::error!(error = %error, "could not store a gaming account credential");
            if outcome.created {
                // Do not leave behind an account that would sync with the wrong key.
                if let Err(error) = self.accounts.delete(outcome.account.id).await {
                    tracing::error!(error = %error, "could not remove a half-linked account");
                }
            }
            return Err(LinkError::Credential);
        }
        Ok(outcome)
    }
}

/// The reason recorded in the audit log when the adapter refuses a link.
fn failure_reason(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Unauthorized => "rejected",
        ProviderError::NotFound => "not_found",
        ProviderError::InvalidResponse { .. } => "invalid_response",
        error if error.is_transient() => "provider_unavailable",
        _ => "provider_error",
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
    use ah_provider_sdk::{AuthMethod, Capability, GamingProvider};
    use async_trait::async_trait;
    use chrono::TimeZone;

    use super::*;
    use crate::persistence::{
        GamingAccountRepository, ProviderConfigOverrides, ProviderConfigRepository,
    };
    use crate::secrets::{SecretCipher, SecretContext};
    use crate::testing::{
        InMemoryAccounts, InMemoryAuditLog, InMemoryLinkAttempts, InMemoryProviderConfig,
        SequentialTokens, StaticInstanceSettings, UnconfiguredCipher, VisibleCipher,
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

    /// A provider linked with a form: a username and an optional key of the user's own.
    struct FormProvider(ProviderDescriptor);

    fn form_like() -> ProviderDescriptor {
        ProviderDescriptor::new(
            ProviderId::new("retro").unwrap(),
            "Retro",
            IntegrationStatus::InDevelopment,
            "Test provider linked by username.",
        )
        .with_auth_methods([AuthMethod::PublicProfile])
        .with_link_field(LinkField::text("username", "Username"))
        .with_link_field(LinkField::secret("api_key", "Web API key").optional())
        .with_capabilities([Capability::Profile, Capability::AchievementSchema])
    }

    #[async_trait]
    impl GamingProvider for FormProvider {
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
        async fn begin_link(&self, _: LinkRequest) -> Result<LinkChallenge, ProviderError> {
            Ok(LinkChallenge::Input {
                fields: self.0.link_form.clone(),
            })
        }
        async fn complete_link(
            &self,
            response: LinkResponse,
        ) -> Result<LinkedAccount, ProviderError> {
            let LinkResponse::Input { values } = response else {
                return Err(ProviderError::InvalidResponse {
                    reason: "redirect".into(),
                });
            };
            let username = values["username"].expose_secret().trim().to_owned();
            let key = values.get("api_key").cloned();
            match username.as_str() {
                "ghost" => return Err(ProviderError::NotFound),
                "down" => {
                    return Err(ProviderError::Unavailable {
                        reason: "down".into(),
                    });
                }
                _ => {}
            }
            if key.as_ref().is_some_and(|key| key.expose_secret() == "bad") {
                return Err(ProviderError::Unauthorized);
            }
            Ok(LinkedAccount {
                external_id: ah_domain::ExternalAccountId::new(format!("id-{username}")).unwrap(),
                display_name: Field::Available(username),
                avatar_url: Field::Unavailable,
                profile_url: Field::Unavailable,
                ownership: AccountOwnership::PublicProfile,
                credential: key,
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
        vault: Arc<CredentialVault>,
        accounts: Arc<InMemoryAccounts>,
        attempts: Arc<InMemoryLinkAttempts>,
        audit: Arc<InMemoryAuditLog>,
        config: Arc<InMemoryProviderConfig>,
        registry: Arc<ProviderRegistry>,
        settings: Arc<ProviderSettingsService>,
    }

    fn harness(public_url: Option<&str>) -> Harness {
        harness_with(public_url, Arc::new(UnconfiguredCipher))
    }

    fn harness_with(public_url: Option<&str>, cipher: Arc<dyn SecretCipher>) -> Harness {
        let registry = Arc::new(
            ProviderRegistry::builder()
                .adapter(Arc::new(FakeProvider(steam_like())))
                .adapter(Arc::new(FormProvider(form_like())))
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
        let vault = Arc::new(CredentialVault::new(cipher, accounts.clone()));
        let service = LinkingService::new(
            registry.clone(),
            settings.clone(),
            accounts.clone(),
            attempts.clone(),
            vault.clone(),
            Arc::new(SequentialTokens::default()),
            audit.clone(),
            public_url.map(|url| Url::parse(url).unwrap()),
        );
        Harness {
            service,
            vault,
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

    fn retro_id() -> ProviderId {
        ProviderId::new("retro").unwrap()
    }

    fn form(values: &[(&str, &str)]) -> BTreeMap<String, SecretString> {
        values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), SecretString::from(*value)))
            .collect()
    }

    async fn link_form(
        h: &Harness,
        user: &User,
        values: &[(&str, &str)],
    ) -> Result<LinkOutcome, LinkError> {
        h.service
            .link_with_form(
                user,
                &retro_id(),
                form(values),
                &ClientInfo::default(),
                now(),
            )
            .await
    }

    #[tokio::test]
    async fn form_providers_are_linkable_without_a_public_url() {
        let h = harness(None);
        let retro = availability(&h, "retro").await;
        assert!(retro.linkable, "{retro:?}");
        let descriptor = h.registry.descriptor(&retro_id()).unwrap();
        let names: Vec<_> = h
            .service
            .link_form(descriptor)
            .into_iter()
            .map(|field| field.name)
            .collect();
        assert_eq!(
            names,
            ["username"],
            "no key input without an encryption key"
        );

        let with_vault = harness_with(None, Arc::new(VisibleCipher));
        let names: Vec<_> = with_vault
            .service
            .link_form(descriptor)
            .into_iter()
            .map(|field| field.name)
            .collect();
        assert_eq!(names, ["username", "api_key"]);

        let begin = h.service.begin(&user("alice"), &retro_id(), now()).await;
        assert!(matches!(begin, Err(LinkError::NotLinkable(_))));
        assert!(h.attempts.0.lock().unwrap().is_empty());
        let steam_by_form = h
            .service
            .link_with_form(
                &user("alice"),
                &steam_id(),
                form(&[("username", "x")]),
                &ClientInfo::default(),
                now(),
            )
            .await;
        assert!(matches!(steam_by_form, Err(LinkError::NotLinkable(_))));
    }

    #[tokio::test]
    async fn links_a_public_profile_from_the_form() {
        let h = harness(None);
        let alice = user("alice");
        let outcome = link_form(
            &h,
            &alice,
            &[("username", " PixelPilgrim "), ("api_key", "")],
        )
        .await
        .unwrap();
        assert!(outcome.created);
        assert_eq!(outcome.account.external_id.as_str(), "id-PixelPilgrim");
        assert_eq!(outcome.account.ownership, AccountOwnership::PublicProfile);
        assert!(h.vault.load(outcome.account.id).await.unwrap().is_none());
        assert_eq!(h.audit.actions(), vec!["gaming_account.linked"]);
    }

    #[tokio::test]
    async fn checks_the_form_values() {
        let h = harness(None);
        let alice = user("alice");
        assert_eq!(
            link_form(&h, &alice, &[("username", "  ")])
                .await
                .unwrap_err(),
            LinkError::InvalidInput {
                field: "username".into(),
                reason: "is required".into()
            }
        );
        assert_eq!(
            link_form(&h, &alice, &[("username", "a"), ("password", "x")])
                .await
                .unwrap_err(),
            LinkError::InvalidInput {
                field: "password".into(),
                reason: "is not part of the link form".into()
            }
        );
        let key_without_vault = link_form(&h, &alice, &[("username", "a"), ("api_key", "k")])
            .await
            .unwrap_err();
        assert_eq!(
            key_without_vault,
            LinkError::NotLinkable(
                "Web API key cannot be stored on this instance: AH_ENCRYPTION_KEY is not set"
                    .into()
            )
        );
        assert!(h.accounts.list_for_user(alice.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn explains_why_the_provider_refused() {
        let h = harness_with(None, Arc::new(VisibleCipher));
        let alice = user("alice");
        assert_eq!(
            link_form(&h, &alice, &[("username", "ghost")])
                .await
                .unwrap_err(),
            LinkError::AccountNotFound
        );
        assert_eq!(
            link_form(&h, &alice, &[("username", "a"), ("api_key", "bad")])
                .await
                .unwrap_err(),
            LinkError::CredentialRejected
        );
        assert_eq!(
            link_form(&h, &alice, &[("username", "down")])
                .await
                .unwrap_err(),
            LinkError::ProviderUnavailable { retry_after: None }
        );
        let reasons: Vec<_> = h
            .audit
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|event| event.metadata["reason"].clone())
            .collect();
        assert_eq!(
            reasons,
            ["not_found", "credential_rejected", "provider_unavailable"]
        );
        assert!(h.accounts.list_for_user(alice.id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn stores_the_users_own_key_encrypted_and_replaces_it_on_relink() {
        let h = harness_with(None, Arc::new(VisibleCipher));
        let alice = user("alice");
        let first = link_form(&h, &alice, &[("username", "a"), ("api_key", "own-key")])
            .await
            .unwrap();
        let stored = h.vault.load(first.account.id).await.unwrap().unwrap();
        assert_eq!(stored.expose_secret(), "own-key");
        let raw = h.accounts.1.lock().unwrap()[&first.account.id].clone();
        assert!(
            raw.ciphertext
                .starts_with(SecretContext::gaming_account(first.account.id).as_bytes()),
            "stored through the cipher, bound to the account"
        );

        let again = link_form(&h, &alice, &[("username", "a")]).await.unwrap();
        assert!(!again.created);
        assert_eq!(again.account.id, first.account.id);
        assert!(
            h.vault.load(first.account.id).await.unwrap().is_none(),
            "linking again without a key goes back to the instance key"
        );
    }

    #[tokio::test]
    async fn a_key_that_cannot_be_stored_leaves_no_account() {
        /// Configured, but every encryption fails.
        struct BrokenCipher;
        impl SecretCipher for BrokenCipher {
            fn is_configured(&self) -> bool {
                true
            }
            fn encrypt(
                &self,
                _: &SecretString,
                _: &SecretContext,
            ) -> Result<crate::secrets::EncryptedSecret, crate::secrets::CipherError> {
                Err(crate::secrets::CipherError::Encryption)
            }
            fn decrypt(
                &self,
                _: &crate::secrets::EncryptedSecret,
                _: &SecretContext,
            ) -> Result<SecretString, crate::secrets::CipherError> {
                Err(crate::secrets::CipherError::Decryption)
            }
        }

        let h = harness_with(None, Arc::new(BrokenCipher));
        let alice = user("alice");
        assert_eq!(
            link_form(&h, &alice, &[("username", "a"), ("api_key", "k")])
                .await
                .unwrap_err(),
            LinkError::Credential
        );
        assert!(h.accounts.list_for_user(alice.id).await.unwrap().is_empty());
    }
}
