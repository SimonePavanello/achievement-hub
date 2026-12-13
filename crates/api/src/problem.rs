//! API errors as RFC 9457 problem details (`application/problem+json`).
//!
//! Each problem type has a stable URN (`urn:achievementhub:problem:<slug>`), so clients can
//! branch on `type` without parsing messages.

use std::collections::BTreeMap;
use std::time::Duration;

use ah_application::accounts::AccountError;
use ah_application::auth::AuthError;
use ah_application::linking::LinkError;
use ah_application::persistence::RepositoryError;
use ah_application::progress::QueryError;
use ah_application::provider_config::ProviderConfigError;
use ah_application::sync::SyncError;
use axum::Json;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

/// Media type of problem responses.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// Messages per request field, keyed by field path (`rate_limit.daily_cap`).
pub type FieldErrors = BTreeMap<String, Vec<String>>;

/// RFC 9457 problem details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Problem {
    /// URI identifying the problem type, for example `urn:achievementhub:problem:not-found`.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// Short, human-readable summary of the problem type.
    pub title: String,
    /// HTTP status code.
    pub status: u16,
    /// Explanation specific to this occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// For `validation-failed`: what is wrong with each field of the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<FieldErrors>,
}

/// An error returned by a handler, rendered as a problem response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    status: StatusCode,
    slug: &'static str,
    title: &'static str,
    detail: Option<String>,
    errors: Option<FieldErrors>,
    headers: Vec<(HeaderName, HeaderValue)>,
}

impl ApiError {
    fn new(status: StatusCode, slug: &'static str, title: &'static str) -> Self {
        Self {
            status,
            slug,
            title,
            detail: None,
            errors: None,
            headers: Vec::new(),
        }
    }

    /// Adds an explanation of this occurrence.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The resource does not exist.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not-found", "Resource not found").with_detail(detail)
    }

    /// The request body could not be read as the expected JSON document.
    pub fn malformed_request(detail: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "malformed-request",
            "Malformed request",
        )
        .with_detail(detail)
    }

    /// The request is well formed but some fields are invalid.
    pub fn validation(errors: FieldErrors) -> Self {
        let mut error = Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation-failed",
            "Validation failed",
        )
        .with_detail("Some fields are invalid.");
        error.errors = Some(errors);
        error
    }

    /// One invalid field.
    pub fn invalid_field(field: &str, message: impl Into<String>) -> Self {
        Self::validation(FieldErrors::from([(
            field.to_owned(),
            vec![message.into()],
        )]))
    }

    /// No valid session was presented.
    pub fn unauthenticated() -> Self {
        let mut error = Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "Authentication required",
        )
        .with_detail("Sign in to continue.");
        error
            .headers
            .push((header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer")));
        error
    }

    /// The signed-in user may not do this.
    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden").with_detail(detail)
    }

    /// Too many attempts; the client may retry after the given time.
    pub fn too_many_requests(retry_after: Duration) -> Self {
        let seconds = retry_after.as_secs() + u64::from(retry_after.subsec_nanos() > 0);
        let mut error = Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too-many-requests",
            "Too many requests",
        )
        .with_detail(format!(
            "Too many attempts. Try again in {seconds} seconds."
        ));
        error
            .headers
            .push((header::RETRY_AFTER, HeaderValue::from(seconds.max(1))));
        error
    }

    /// The body is not JSON.
    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported-media-type",
            "Unsupported media type",
        )
        .with_detail("Send the request body as application/json.")
    }

    /// The body exceeds the size limit.
    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload-too-large",
            "Payload too large",
        )
        .with_detail("The request body is too large.")
    }

    /// Something failed on the server. Details go to the log, never to the client.
    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal server error",
        )
        .with_detail("The request could not be completed. Details are in the server log.")
    }

    /// A dependency (the database) is down.
    pub fn unavailable() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "service-unavailable",
            "Service unavailable",
        )
        .with_detail("A dependency of the service is unavailable. Try again later.")
    }

    /// The problem body for this error.
    pub fn problem(&self) -> Problem {
        Problem {
            problem_type: format!("urn:achievementhub:problem:{}", self.slug),
            title: self.title.to_owned(),
            status: self.status.as_u16(),
            detail: self.detail.clone(),
            errors: self.errors.clone(),
        }
    }

    /// The HTTP status.
    pub fn status(&self) -> StatusCode {
        self.status
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.problem())).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON));
        for (name, value) in self.headers {
            headers.insert(name, value);
        }
        response
    }
}

impl From<RepositoryError> for ApiError {
    fn from(error: RepositoryError) -> Self {
        if let RepositoryError::Unavailable(_) = error {
            tracing::warn!(error = %error, "the database is unavailable");
            return Self::unavailable();
        }
        tracing::error!(error = %error, "repository error");
        Self::internal()
    }
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::InvalidEmail => Self::invalid_field("email", error.to_string()),
            AuthError::InvalidDisplayName => Self::invalid_field("display_name", error.to_string()),
            AuthError::WeakPassword(problem) => {
                Self::invalid_field("password", problem.to_string())
            }
            AuthError::EmailTaken => Self::new(
                StatusCode::CONFLICT,
                "email-taken",
                "Email already registered",
            )
            .with_detail("An account with this email already exists."),
            AuthError::RegistrationClosed => Self::new(
                StatusCode::FORBIDDEN,
                "registration-closed",
                "Registration closed",
            )
            .with_detail("This instance does not accept new accounts. Ask its administrator."),
            AuthError::InvalidCredentials => Self::new(
                StatusCode::UNAUTHORIZED,
                "invalid-credentials",
                "Invalid credentials",
            )
            .with_detail("Invalid email or password."),
            AuthError::Throttled { retry_after } => Self::too_many_requests(retry_after),
            AuthError::Unauthenticated => Self::unauthenticated(),
            AuthError::Hashing => {
                tracing::error!("password hashing failed");
                Self::internal()
            }
            AuthError::Repository(error) => error.into(),
        }
    }
}

impl From<AccountError> for ApiError {
    fn from(error: AccountError) -> Self {
        match error {
            AccountError::NotFound => Self::not_found("No gaming account with this ID exists."),
            AccountError::Repository(error) => error.into(),
        }
    }
}

impl From<LinkError> for ApiError {
    fn from(error: LinkError) -> Self {
        match error {
            LinkError::UnknownProvider => Self::not_found("No provider with this ID exists."),
            LinkError::NotLinkable(reason) => Self::new(
                StatusCode::CONFLICT,
                "provider-not-linkable",
                "Provider not linkable",
            )
            .with_detail(format!("{reason}.")),
            LinkError::Throttled { retry_after } => Self::too_many_requests(retry_after),
            LinkError::InvalidState => Self::new(
                StatusCode::BAD_REQUEST,
                "link-expired",
                "Link request expired",
            )
            .with_detail("This link request is unknown, expired or already used. Start again."),
            LinkError::Rejected => {
                Self::new(StatusCode::FORBIDDEN, "link-rejected", "Link rejected")
                    .with_detail("The provider did not confirm the account.")
            }
            LinkError::InvalidInput { field, reason } => {
                Self::invalid_field(&format!("values.{field}"), reason)
            }
            LinkError::AccountNotFound => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "link-account-not-found",
                "Account not found",
            )
            .with_detail(
                "The provider has no account with these details. Check the spelling and that \
                 the profile is public.",
            ),
            LinkError::CredentialRejected => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "link-credential-rejected",
                "Key rejected",
            )
            .with_detail(
                "The provider rejected the key. Check it, or leave it empty to use the \
                 instance's key.",
            ),
            LinkError::ProviderUnavailable { retry_after } => {
                let mut error = Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "provider-unavailable",
                    "Provider unavailable",
                )
                .with_detail("The provider cannot be reached right now. Try again later.");
                if let Some(retry_after) = retry_after {
                    let seconds = retry_after.as_secs().max(1);
                    error
                        .headers
                        .push((header::RETRY_AFTER, HeaderValue::from(seconds)));
                }
                error
            }
            LinkError::Credential => Self::internal(),
            LinkError::Repository(error) => error.into(),
        }
    }
}

impl From<QueryError> for ApiError {
    fn from(error: QueryError) -> Self {
        match error {
            QueryError::AccountNotFound | QueryError::GameNotFound => {
                Self::not_found("No game with this ID exists among your accounts.")
            }
            QueryError::UnknownProvider(_) => {
                tracing::error!(error = %error, "synchronized data of an unknown provider");
                Self::internal()
            }
            QueryError::Repository(error) => error.into(),
        }
    }
}

impl From<SyncError> for ApiError {
    fn from(error: SyncError) -> Self {
        match error {
            SyncError::NotFound => Self::not_found("No gaming account with this ID exists."),
            SyncError::NotSyncable(reason) => Self::new(
                StatusCode::CONFLICT,
                "not-syncable",
                "Account cannot be synchronized",
            )
            .with_detail(format!("{reason}.")),
            SyncError::Throttled { retry_after } => Self::too_many_requests(retry_after),
            SyncError::Repository(error) => error.into(),
        }
    }
}

impl From<ProviderConfigError> for ApiError {
    fn from(error: ProviderConfigError) -> Self {
        match error {
            ProviderConfigError::UnknownProvider(_) => {
                Self::not_found("No provider with this ID exists.")
            }
            ProviderConfigError::Unavailable(_) => Self::new(
                StatusCode::CONFLICT,
                "provider-unavailable",
                "Provider unavailable",
            )
            .with_detail(error.to_string()),
            ProviderConfigError::IntervalTooShort => {
                Self::invalid_field("sync_interval_minutes", error.to_string())
            }
            ProviderConfigError::InvalidRateLimit => {
                Self::invalid_field("rate_limit", error.to_string())
            }
            ProviderConfigError::DailyCapTooHigh(_) => {
                Self::invalid_field("rate_limit.daily_cap", error.to_string())
            }
            ProviderConfigError::UndeclaredSetting(_) => {
                tracing::error!(error = %error, "provider configuration error");
                Self::internal()
            }
            ProviderConfigError::Repository(error) => error.into(),
        }
    }
}

/// Fallback for paths that match no route.
pub async fn not_found_fallback() -> ApiError {
    ApiError::not_found("No resource exists at this path.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_rfc_9457_fields() {
        let problem = ApiError::not_found("Unknown provider: foo").problem();
        let json = serde_json::to_value(&problem).unwrap();
        assert_eq!(json["type"], "urn:achievementhub:problem:not-found");
        assert_eq!(json["title"], "Resource not found");
        assert_eq!(json["status"], 404);
        assert_eq!(json["detail"], "Unknown provider: foo");
        assert!(json.get("errors").is_none());
    }

    #[test]
    fn uses_the_problem_media_type() {
        let response = ApiError::not_found("missing").into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CONTENT_TYPE], PROBLEM_JSON);
    }

    #[test]
    fn throttling_rounds_retry_after_up() {
        let response = ApiError::too_many_requests(Duration::from_millis(2_100)).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "3");
    }

    #[test]
    fn server_errors_hide_their_cause() {
        let error = ApiError::from(RepositoryError::Corrupt("secret detail".into()));
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!format!("{:?}", error.problem()).contains("secret detail"));
        let error = ApiError::from(RepositoryError::Unavailable("down".into()));
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
