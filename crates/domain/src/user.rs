//! AchievementHub users.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::UserId;
use crate::macros::string_enum;

/// A syntactically plausible email address. Full RFC 5322 validation is deliberately not
/// attempted: ownership is proven by verification, not by parsing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EmailAddress(String);

impl EmailAddress {
    /// Maximum length (RFC 5321 path limit).
    pub const MAX_LEN: usize = 254;

    /// Validates an address: trimmed, at most 254 bytes, no whitespace, exactly one `@` with
    /// text on both sides and a dot in the domain.
    pub fn new(value: impl Into<String>) -> Result<Self, UserError> {
        let value = value.into().trim().to_owned();
        let valid = value.len() <= Self::MAX_LEN
            && !value.chars().any(char::is_whitespace)
            && value.matches('@').count() == 1
            && value.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && domain.contains('.')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
            });
        if valid {
            Ok(Self(value))
        } else {
            Err(UserError::InvalidEmail)
        }
    }

    /// The address as entered (trimmed).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Lower-cased form used for uniqueness and lookups.
    pub fn normalized(&self) -> String {
        self.0.to_lowercase()
    }
}

impl fmt::Display for EmailAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for EmailAddress {
    type Error = UserError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<EmailAddress> for String {
    fn from(email: EmailAddress) -> Self {
        email.0
    }
}

/// Validation errors for users.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UserError {
    #[error("invalid email address")]
    InvalidEmail,
    #[error("the display name must contain 1 to 64 characters")]
    InvalidDisplayName,
}

string_enum! {
    /// What a user may do on this instance.
    pub enum UserRole {
        /// Manages the instance: provider settings and, later, users. The first user is an admin.
        Admin => "admin",
        /// Tracks their own achievements.
        Member => "member",
    }
}

/// An AchievementHub account. Credentials are not part of the domain entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub email: EmailAddress,
    pub display_name: String,
    pub role: UserRole,
    pub created_at: DateTime<Utc>,
    pub disabled_at: Option<DateTime<Utc>>,
}

impl User {
    /// Maximum display name length, in characters.
    pub const MAX_DISPLAY_NAME_CHARS: usize = 64;

    /// Creates a new, enabled member.
    pub fn new(
        email: EmailAddress,
        display_name: impl Into<String>,
        now: DateTime<Utc>,
    ) -> Result<Self, UserError> {
        let display_name = display_name.into().trim().to_owned();
        let length = display_name.chars().count();
        if length == 0 || length > Self::MAX_DISPLAY_NAME_CHARS {
            return Err(UserError::InvalidDisplayName);
        }
        Ok(Self {
            id: UserId::new(),
            email,
            display_name,
            role: UserRole::Member,
            created_at: now,
            disabled_at: None,
        })
    }

    /// `true` unless the user was disabled.
    pub fn is_active(&self) -> bool {
        self.disabled_at.is_none()
    }

    /// `true` for administrators.
    pub fn is_admin(&self) -> bool {
        self.role == UserRole::Admin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plausible_addresses_and_normalizes_case() {
        let email = EmailAddress::new("  Player.One@Example.org ").unwrap();
        assert_eq!(email.as_str(), "Player.One@Example.org");
        assert_eq!(email.normalized(), "player.one@example.org");
    }

    #[test]
    fn rejects_implausible_addresses() {
        let too_long = format!("{}@example.org", "a".repeat(250));
        for value in [
            "",
            "player",
            "@example.org",
            "player@",
            "player@localhost",
            "pla yer@example.org",
            "a@b@example.org",
            "player@.example.org",
            too_long.as_str(),
        ] {
            assert_eq!(
                EmailAddress::new(value),
                Err(UserError::InvalidEmail),
                "{value:?}"
            );
        }
    }

    #[test]
    fn creates_enabled_users_with_a_trimmed_name() {
        let email = EmailAddress::new("player@example.org").unwrap();
        let user = User::new(email, "  Player One  ", Utc::now()).unwrap();
        assert_eq!(user.display_name, "Player One");
        assert!(user.is_active());
        assert!(!user.is_admin(), "new users are members");
    }

    #[test]
    fn rejects_empty_or_long_display_names() {
        let email = EmailAddress::new("player@example.org").unwrap();
        assert_eq!(
            User::new(email.clone(), "   ", Utc::now()),
            Err(UserError::InvalidDisplayName)
        );
        assert_eq!(
            User::new(email, "x".repeat(65), Utc::now()),
            Err(UserError::InvalidDisplayName)
        );
    }
}
