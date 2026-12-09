//! API errors as RFC 9457 problem details (`application/problem+json`).
//!
//! Each problem type has a stable URN (`urn:achievementhub:problem:<slug>`), so clients can
//! branch on `type` without parsing messages.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

/// Media type of problem responses.
pub const PROBLEM_JSON: &str = "application/problem+json";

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
}

/// An error returned by a handler, rendered as a problem response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    status: StatusCode,
    slug: &'static str,
    title: &'static str,
    detail: Option<String>,
}

impl ApiError {
    /// The resource does not exist.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            slug: "not-found",
            title: "Resource not found",
            detail: Some(detail.into()),
        }
    }

    /// The problem body for this error.
    pub fn problem(&self) -> Problem {
        Problem {
            problem_type: format!("urn:achievementhub:problem:{}", self.slug),
            title: self.title.to_owned(),
            status: self.status.as_u16(),
            detail: self.detail.clone(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.problem())).into_response();
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON));
        response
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
    }

    #[test]
    fn uses_the_problem_media_type() {
        let response = ApiError::not_found("missing").into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CONTENT_TYPE], PROBLEM_JSON);
    }
}
