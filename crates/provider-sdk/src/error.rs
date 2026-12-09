//! Classified provider errors.

use std::time::Duration;

use crate::capability::Capability;

/// Errors an adapter can return. The classification lets the core decide what to do
/// (retry, back off, ask the user to act) without knowing the provider.
///
/// Messages must never contain API keys, tokens or full request URLs with query strings.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// The provider does not support this operation. Never retried.
    #[error("the provider does not support {0:?}")]
    Unsupported(Capability),
    /// The instance is missing configuration, such as an API key.
    #[error("the provider is not configured: {0}")]
    NotConfigured(String),
    /// Credentials were rejected or have expired. The user must link the account again.
    #[error("the provider rejected the credentials")]
    Unauthorized,
    /// The profile, or its game details, are private. The user must change a privacy setting.
    #[error("the profile or its game details are private")]
    PrivateProfile,
    /// The account or game does not exist on the provider.
    #[error("the account or game was not found")]
    NotFound,
    /// The provider asked us to slow down.
    #[error("rate limited by the provider")]
    RateLimited { retry_after: Option<Duration> },
    /// Network failure, timeout or server error.
    #[error("the provider is unavailable: {reason}")]
    Unavailable { reason: String },
    /// The response did not match the documented format (the API may have changed).
    #[error("unexpected response from the provider: {reason}")]
    InvalidResponse { reason: String },
}

impl ProviderError {
    /// `true` for errors that may go away on their own and are worth retrying with backoff.
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::Unavailable { .. })
    }

    /// `true` for errors only the user can fix (re-link, change privacy settings).
    pub fn requires_user_action(&self) -> bool {
        matches!(self, Self::Unauthorized | Self::PrivateProfile)
    }

    /// The delay the provider asked for, if any.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after } => *retry_after,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors() {
        let rate_limited = ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(30)),
        };
        assert!(rate_limited.is_transient());
        assert_eq!(rate_limited.retry_after(), Some(Duration::from_secs(30)));

        assert!(
            ProviderError::Unavailable {
                reason: "timeout".into()
            }
            .is_transient()
        );
        assert!(ProviderError::Unauthorized.requires_user_action());
        assert!(ProviderError::PrivateProfile.requires_user_action());

        for permanent in [
            ProviderError::Unsupported(Capability::RecentUnlocks),
            ProviderError::NotFound,
            ProviderError::InvalidResponse {
                reason: "missing field".into(),
            },
        ] {
            assert!(!permanent.is_transient(), "{permanent:?}");
            assert_eq!(permanent.retry_after(), None);
        }
    }
}
