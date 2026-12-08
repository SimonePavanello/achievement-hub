//! Validation of lowercase, URL-safe identifiers shared by several domain types.

/// Checks that `value` matches `[a-z][a-z0-9-]*`, is at most `max_len` bytes long, and neither
/// ends with `-` nor contains `--`.
///
/// Returns a static, human-readable reason on failure.
pub(crate) fn validate_slug(value: &str, max_len: usize) -> Result<(), &'static str> {
    if value.is_empty() {
        return Err("must not be empty");
    }
    if value.len() > max_len {
        return Err("is too long");
    }
    if !value.starts_with(|c: char| c.is_ascii_lowercase()) {
        return Err("must start with a lowercase ASCII letter");
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err("may only contain lowercase ASCII letters, digits and '-'");
    }
    if value.ends_with('-') || value.contains("--") {
        return Err("must not end with '-' or contain '--'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_slug;

    #[test]
    fn accepts_valid_slugs() {
        for value in ["steam", "retroachievements", "xbox-network", "gog2", "a"] {
            assert_eq!(validate_slug(value, 32), Ok(()), "{value} should be valid");
        }
    }

    #[test]
    fn rejects_invalid_slugs() {
        let too_long = "a".repeat(33);
        for value in [
            "",
            "Steam",
            "1up",
            "-steam",
            "steam-",
            "st--eam",
            "steam_api",
            "steam id",
            "stéam",
            too_long.as_str(),
        ] {
            assert!(
                validate_slug(value, 32).is_err(),
                "{value:?} should be rejected"
            );
        }
    }
}
