//! Provider catalog endpoints.
//!
//! * `GET /api/v1/providers`: every provider known to this instance, including unavailable ones
//!   (so the UI can explain why they cannot be connected).
//! * `GET /api/v1/providers/{id}`: one provider.

use ah_application::domain::ProviderId;
use ah_application::provider_config::ProviderSetup;
use ah_application::provider_sdk::model::LinkField;
use ah_application::provider_sdk::{
    AuthMethod, Capability, IntegrationStatus, MetricDescriptor, ProviderDescriptor,
};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::problem::ApiError;

/// How far an integration is. Only `available` providers can be connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationStatusDto {
    Available,
    InDevelopment,
    Planned,
    Unavailable,
}

/// How a user links an account. Gaming passwords are never requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub enum AuthMethodDto {
    #[serde(rename = "openid2")]
    OpenId2,
    #[serde(rename = "oauth2")]
    OAuth2,
    #[serde(rename = "api_key")]
    ApiKey,
    #[serde(rename = "public_profile")]
    PublicProfile,
}

/// A kind of data the provider can supply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityDto {
    Profile,
    Library,
    Playtime,
    AchievementSchema,
    AchievementProgress,
    UnlockTimestamps,
    HiddenAchievements,
    GlobalRarity,
    AchievementPoints,
    TrophyGrades,
    HardcoreMode,
    CompletionAwards,
    RecentUnlocks,
}

/// A provider-specific score. Scores of different kinds are never added together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MetricDto {
    /// Metric identifier, `<provider>:<metric>`, for example `retroachievements:points`.
    pub kind: String,
    /// Human-readable name.
    pub label: String,
}

/// A gaming provider and the state of its integration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProviderDto {
    /// Stable identifier, for example `steam`.
    pub id: String,
    pub name: String,
    pub status: IntegrationStatusDto,
    /// What the integration uses, or what the platform offers.
    pub summary: String,
    /// Why the provider cannot be integrated. Set only when `status` is `unavailable`.
    pub unavailable_reason: Option<String>,
    pub auth_methods: Vec<AuthMethodDto>,
    /// What the integration supplies (or will supply, while it is planned).
    pub capabilities: Vec<CapabilityDto>,
    pub metrics: Vec<MetricDto>,
    pub documentation_url: Option<String>,
    pub terms_url: Option<String>,
    /// Where the integration stands on the roadmap, for example "Milestone 3".
    pub roadmap: Option<String>,
    /// How the provider is set up on this instance. `null` for unavailable providers, and when
    /// the setup could not be determined.
    pub setup: Option<ProviderSetupDto>,
}

/// How a provider is set up on this instance. Never contains secret values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProviderSetupDto {
    /// The administrator has not disabled the provider.
    pub enabled: bool,
    /// Every required instance setting is present.
    pub configured: bool,
    /// Names of the missing environment variables, for example `STEAM_WEB_API_KEY` or
    /// `AH_PUBLIC_URL`.
    pub missing_settings: Vec<String>,
    /// Accounts can be linked now: the integration exists and the instance is ready for it.
    pub linkable: bool,
    /// How accounts are linked: `redirect` (the provider's sign-in page, through
    /// `POST /api/v1/me/accounts/link/{provider}`) or `form` (the inputs of `link_form`, through
    /// `POST /api/v1/me/accounts/link/{provider}/form`). `null` while the integration is planned.
    pub link_method: Option<LinkMethodDto>,
    /// The inputs of the link form on this instance; empty unless `link_method` is `form`.
    pub link_form: Vec<LinkFieldDto>,
}

/// How accounts of a provider are linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkMethodDto {
    Redirect,
    Form,
}

/// One input of a link form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkFieldDto {
    /// Key of the value in the request, for example `username`.
    pub name: String,
    pub label: String,
    /// One sentence to show under the input.
    pub description: Option<String>,
    /// A key or token: show a password input. Never returned, logged or stored in clear.
    pub secret: bool,
    pub required: bool,
}

impl From<LinkField> for LinkFieldDto {
    fn from(field: LinkField) -> Self {
        Self {
            name: field.name,
            label: field.label,
            description: field.description,
            secret: field.secret,
            required: field.required,
        }
    }
}

impl ProviderSetupDto {
    /// The setup of `descriptor`, with what linking still needs on this instance.
    fn new(state: &AppState, descriptor: &ProviderDescriptor, setup: &ProviderSetup) -> Self {
        let availability = state.linking.availability(descriptor, setup);
        let integrated = state.providers.adapter(&descriptor.id).is_some();
        let link_method = if !integrated {
            None
        } else if descriptor.links_by_redirect() {
            Some(LinkMethodDto::Redirect)
        } else {
            Some(LinkMethodDto::Form)
        };
        Self {
            enabled: setup.enabled,
            configured: availability.missing_settings.is_empty(),
            missing_settings: availability.missing_settings,
            linkable: availability.linkable,
            link_method,
            link_form: state
                .linking
                .link_form(descriptor)
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }
}

/// The provider catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProviderListResponse {
    pub providers: Vec<ProviderDto>,
}

impl From<IntegrationStatus> for IntegrationStatusDto {
    fn from(status: IntegrationStatus) -> Self {
        match status {
            IntegrationStatus::Available => Self::Available,
            IntegrationStatus::InDevelopment => Self::InDevelopment,
            IntegrationStatus::Planned => Self::Planned,
            IntegrationStatus::Unavailable => Self::Unavailable,
        }
    }
}

impl From<AuthMethod> for AuthMethodDto {
    fn from(method: AuthMethod) -> Self {
        match method {
            AuthMethod::OpenId2 => Self::OpenId2,
            AuthMethod::OAuth2 => Self::OAuth2,
            AuthMethod::ProviderApiKey => Self::ApiKey,
            AuthMethod::PublicProfile => Self::PublicProfile,
        }
    }
}

impl From<Capability> for CapabilityDto {
    fn from(capability: Capability) -> Self {
        match capability {
            Capability::Profile => Self::Profile,
            Capability::Library => Self::Library,
            Capability::Playtime => Self::Playtime,
            Capability::AchievementSchema => Self::AchievementSchema,
            Capability::AchievementProgress => Self::AchievementProgress,
            Capability::UnlockTimestamps => Self::UnlockTimestamps,
            Capability::HiddenAchievements => Self::HiddenAchievements,
            Capability::GlobalRarity => Self::GlobalRarity,
            Capability::AchievementPoints => Self::AchievementPoints,
            Capability::TrophyGrades => Self::TrophyGrades,
            Capability::HardcoreMode => Self::HardcoreMode,
            Capability::CompletionAwards => Self::CompletionAwards,
            Capability::RecentUnlocks => Self::RecentUnlocks,
        }
    }
}

impl From<&MetricDescriptor> for MetricDto {
    fn from(metric: &MetricDescriptor) -> Self {
        Self {
            kind: metric.kind.to_string(),
            label: metric.label.clone(),
        }
    }
}

impl From<&ProviderDescriptor> for ProviderDto {
    fn from(descriptor: &ProviderDescriptor) -> Self {
        Self {
            id: descriptor.id.to_string(),
            name: descriptor.display_name.clone(),
            status: descriptor.status.into(),
            summary: descriptor.summary.clone(),
            unavailable_reason: descriptor.unavailable_reason.clone(),
            auth_methods: descriptor
                .auth_methods
                .iter()
                .copied()
                .map(Into::into)
                .collect(),
            capabilities: descriptor.capabilities.iter().map(Into::into).collect(),
            metrics: descriptor.metrics.iter().map(Into::into).collect(),
            documentation_url: descriptor.documentation_url.clone(),
            terms_url: descriptor.terms_url.clone(),
            roadmap: descriptor.roadmap.clone(),
            setup: None,
        }
    }
}

/// Lists every provider known to this instance.
#[utoipa::path(
    get,
    path = "/api/v1/providers",
    tag = "providers",
    responses(
        (status = 200, description = "The provider catalog", body = ProviderListResponse)
    )
)]
pub async fn list_providers(State(state): State<AppState>) -> Json<ProviderListResponse> {
    // The catalog is static; only the setup needs the database. If it cannot be read, the
    // catalog is still served with `setup: null` rather than failing or guessing.
    let setups = match state.provider_settings.all().await {
        Ok(setups) => setups,
        Err(error) => {
            tracing::warn!(error = %error, "could not determine provider setup");
            Vec::new()
        }
    };
    let providers = state
        .providers
        .descriptors()
        .map(|descriptor| {
            let mut dto = ProviderDto::from(descriptor);
            if descriptor.status != IntegrationStatus::Unavailable {
                dto.setup = setups
                    .iter()
                    .find(|setup| setup.provider == descriptor.id)
                    .map(|setup| ProviderSetupDto::new(&state, descriptor, setup));
            }
            dto
        })
        .collect();
    Json(ProviderListResponse { providers })
}

/// Returns one provider.
#[utoipa::path(
    get,
    path = "/api/v1/providers/{id}",
    tag = "providers",
    params(("id" = String, Path, description = "Provider ID, for example `steam`")),
    responses(
        (status = 200, description = "The provider", body = ProviderDto),
        (status = 404, description = "Unknown provider", body = crate::problem::Problem,
            content_type = "application/problem+json")
    )
)]
pub async fn get_provider(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ProviderDto>, ApiError> {
    // The requested ID is not echoed back: the message stays the same for any input.
    let not_found = || ApiError::not_found("No provider with this ID exists.");
    let provider_id = ProviderId::new(id).map_err(|_| not_found())?;
    let descriptor = state
        .providers
        .descriptor(&provider_id)
        .ok_or_else(not_found)?;
    let mut dto = ProviderDto::from(descriptor);
    if descriptor.status != IntegrationStatus::Unavailable {
        match state.provider_settings.setup(&provider_id).await {
            Ok(setup) => dto.setup = Some(ProviderSetupDto::new(&state, descriptor, &setup)),
            Err(error) => tracing::warn!(error = %error, "could not determine provider setup"),
        }
    }
    Ok(Json(dto))
}

/// Routes of this module.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/providers", get(list_providers))
        .route("/api/v1/providers/{id}", get(get_provider))
}
