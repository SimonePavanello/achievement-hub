//! Request extractors: who is calling, the signed-in user, and validated JSON bodies.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};

use ah_application::auth::{AuthenticatedUser, ClientInfo};
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use chrono::Utc;
use serde::de::DeserializeOwned;
use validator::{Validate, ValidationError, ValidationErrors, ValidationErrorsKind};

use crate::AppState;
use crate::problem::{ApiError, FieldErrors};

/// Longest user agent kept for the audit log.
const MAX_USER_AGENT_CHARS: usize = 256;

/// Where the request comes from: IP address and user agent.
///
/// The IP is the TCP peer, or the rightmost `X-Forwarded-For` entry when the operator declares
/// that a trusted proxy (the web app) sits in front of the API (`AH_TRUST_FORWARDED_FOR`).
#[derive(Debug, Clone)]
pub struct Client(pub ClientInfo);

impl FromRequestParts<AppState> for Client {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(client_info(parts, state.trust_forwarded_for)))
    }
}

/// Reads the client information of a request.
pub fn client_info(parts: &Parts, trust_forwarded_for: bool) -> ClientInfo {
    let forwarded = if trust_forwarded_for {
        parts
            .headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .next_back()
            .and_then(|value| value.trim().parse::<IpAddr>().ok())
    } else {
        None
    };
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip());
    let ip = forwarded.or(peer).map(|ip| ip.to_canonical().to_string());

    let user_agent = parts
        .headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .trim()
                .chars()
                .take(MAX_USER_AGENT_CHARS)
                .collect::<String>()
        })
        .filter(|value| !value.is_empty());

    ClientInfo { ip, user_agent }
}

/// The bearer token of the request, if any.
fn bearer_token(parts: &Parts) -> Option<&str> {
    let value = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// The user signed in with `Authorization: Bearer <session token>`. Rejects with 401 otherwise.
#[derive(Debug, Clone)]
pub struct CurrentUser(pub AuthenticatedUser);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = bearer_token(parts).ok_or_else(ApiError::unauthenticated)?;
        let user = state.auth.authenticate(token, Utc::now()).await?;
        Ok(Self(user))
    }
}

/// The signed-in administrator. Rejects with 401 or 403.
#[derive(Debug, Clone)]
pub struct AdminUser(pub AuthenticatedUser);

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let CurrentUser(auth) = CurrentUser::from_request_parts(parts, state).await?;
        if !auth.user.is_admin() {
            return Err(ApiError::forbidden(
                "Only the administrator of this instance can do this.",
            ));
        }
        Ok(Self(auth))
    }
}

/// A JSON body checked with `validator`.
///
/// * 415 without a JSON content type, 413 when the body is too large;
/// * 400 (`malformed-request`) when the body is not the expected JSON document;
/// * 422 (`validation-failed`) with the messages of each invalid field.
///
/// Values from the body are never echoed in errors (it may contain a password).
#[derive(Debug, Clone)]
pub struct ValidatedJson<T>(pub T);

impl<S, T> FromRequest<S> for ValidatedJson<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let Json(value) = Json::<T>::from_request(request, state)
            .await
            .map_err(json_rejection)?;
        value
            .validate()
            .map_err(|errors| ApiError::validation(field_errors(&errors)))?;
        Ok(Self(value))
    }
}

fn json_rejection(rejection: JsonRejection) -> ApiError {
    match rejection.status() {
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ApiError::unsupported_media_type(),
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::payload_too_large(),
        _ => ApiError::malformed_request(
            "The request body is not the JSON document this endpoint expects.",
        ),
    }
}

/// Flattens validation errors into `field.path -> messages`.
pub fn field_errors(errors: &ValidationErrors) -> FieldErrors {
    let mut out = FieldErrors::new();
    collect(errors, "", &mut out);
    out
}

fn collect(errors: &ValidationErrors, prefix: &str, out: &mut FieldErrors) {
    for (field, kind) in errors.errors() {
        let path = if prefix.is_empty() {
            field.to_string()
        } else {
            format!("{prefix}.{field}")
        };
        match kind {
            ValidationErrorsKind::Field(list) => out
                .entry(path)
                .or_default()
                .extend(list.iter().map(message)),
            ValidationErrorsKind::Struct(nested) => collect(nested, &path, out),
            ValidationErrorsKind::List(items) => {
                for (index, nested) in items {
                    collect(nested, &format!("{path}[{index}]"), out);
                }
            }
        }
    }
}

fn message(error: &ValidationError) -> String {
    error.message.as_ref().map_or_else(
        || format!("is invalid ({})", error.code),
        ToString::to_string,
    )
}

#[cfg(test)]
mod tests {
    use axum::http::Request as HttpRequest;

    use super::*;

    fn parts(headers: &[(&str, &str)], peer: Option<&str>) -> Parts {
        let mut builder = HttpRequest::builder().uri("/");
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let (mut parts, ()) = builder.body(()).unwrap().into_parts();
        if let Some(peer) = peer {
            parts
                .extensions
                .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        }
        parts
    }

    #[test]
    fn uses_the_peer_address_unless_a_proxy_is_trusted() {
        let request = parts(
            &[("x-forwarded-for", "198.51.100.1, 203.0.113.9")],
            Some("172.18.0.5:41000"),
        );
        assert_eq!(
            client_info(&request, false).ip.as_deref(),
            Some("172.18.0.5")
        );
        assert_eq!(
            client_info(&request, true).ip.as_deref(),
            Some("203.0.113.9"),
            "the entry added by the trusted proxy, not the spoofable leftmost one"
        );
    }

    #[test]
    fn ignores_malformed_forwarded_addresses() {
        let request = parts(
            &[("x-forwarded-for", "not-an-ip")],
            Some("[::ffff:10.0.0.7]:80"),
        );
        assert_eq!(client_info(&request, true).ip.as_deref(), Some("10.0.0.7"));
    }

    #[test]
    fn bounds_the_user_agent() {
        let long = "x".repeat(1_000);
        let request = parts(&[("user-agent", &long)], None);
        let client = client_info(&request, false);
        assert_eq!(client.user_agent.map(|agent| agent.len()), Some(256));
        assert_eq!(client.ip, None);
    }

    #[test]
    fn reads_bearer_tokens_only() {
        assert_eq!(
            bearer_token(&parts(&[("authorization", "Bearer abc")], None)),
            Some("abc")
        );
        assert_eq!(
            bearer_token(&parts(&[("authorization", "bearer  abc ")], None)),
            Some("abc")
        );
        assert_eq!(
            bearer_token(&parts(&[("authorization", "Basic abc")], None)),
            None
        );
        assert_eq!(
            bearer_token(&parts(&[("authorization", "Bearer ")], None)),
            None
        );
        assert_eq!(bearer_token(&parts(&[], None)), None);
    }
}
