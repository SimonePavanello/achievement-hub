//! Configuration loaded from environment variables.
//!
//! Every setting has a documented default except `DATABASE_URL`. Secrets are wrapped in
//! [`SecretString`] so they never appear in `Debug` output or logs, and error messages never echo
//! secret values. See `.env.example` for the full list of variables.

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use secrecy::zeroize::Zeroizing;
use secrecy::{SecretBox, SecretString};

/// Complete runtime configuration of the API process.
#[derive(Debug)]
pub struct Settings {
    pub server: ServerSettings,
    pub database: DatabaseSettings,
    pub telemetry: TelemetrySettings,
    pub encryption: EncryptionSettings,
    pub auth: AuthConfig,
    pub sync: SyncConfig,
}

/// Background synchronization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncConfig {
    /// `AH_SYNC_ENABLED`, default `true`. When `false`, nothing is synchronized in the
    /// background and queued syncs wait (useful for maintenance).
    pub enabled: bool,
    /// `AH_DEFAULT_LOCALE`, default `en`: the language (BCP 47) requested from providers for
    /// game and achievement names, for example `it`.
    pub locale: String,
}

/// HTTP server settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    /// `AH_BIND_ADDRESS`, default `0.0.0.0:8080`.
    pub bind_address: SocketAddr,
    /// `AH_CORS_ALLOWED_ORIGINS`, comma-separated, default empty (no cross-origin access).
    /// The web UI talks to the API server-side, so CORS is only needed for other clients.
    pub cors_allowed_origins: Vec<String>,
    /// `AH_PUBLIC_URL`: where browsers reach the web UI, for example `https://hub.example.org`.
    /// Providers that link through a sign-in page (Steam OpenID) send users back there.
    pub public_url: Option<url::Url>,
}

/// PostgreSQL settings.
#[derive(Debug)]
pub struct DatabaseSettings {
    /// `DATABASE_URL` (required), for example `postgres://user:password@host:5432/db`.
    pub url: SecretString,
    /// `AH_DATABASE_MAX_CONNECTIONS`, default 10.
    pub max_connections: u32,
    /// `AH_DATABASE_ACQUIRE_TIMEOUT_SECS`, default 5.
    pub acquire_timeout: Duration,
    /// `AH_DATABASE_CONNECT_ATTEMPTS`, default 10. Attempts at startup, with exponential backoff.
    pub connect_attempts: u32,
    /// `AH_DATABASE_RUN_MIGRATIONS`, default `true`. Applies embedded migrations at startup.
    pub run_migrations: bool,
}

/// Logging settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetrySettings {
    /// `AH_LOG`, falling back to `RUST_LOG`, default `info,sqlx=warn`. `EnvFilter` syntax.
    pub log_filter: String,
    /// `AH_LOG_FORMAT`: `pretty` (default) or `json`.
    pub log_format: LogFormat,
}

/// Accounts and sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    /// `AH_REGISTRATION_OPEN`, default `false`. The first user can always register (and
    /// becomes admin); after that, registration needs this flag.
    pub registration_open: bool,
    /// `AH_SESSION_LIFETIME_DAYS`, default 30: absolute lifetime of a session.
    pub session_lifetime_days: u32,
    /// `AH_SESSION_IDLE_DAYS`, default 7: a session ends after this long without activity.
    pub session_idle_days: u32,
    /// `AH_TRUST_FORWARDED_FOR`, default `false`. Take the client IP from `X-Forwarded-For`.
    /// Enable it only when every request reaches the API through a trusted proxy (the web
    /// container in Docker Compose).
    pub trust_forwarded_for: bool,
}

/// Keys that encrypt stored credentials (AES-256-GCM).
#[derive(Debug, Default)]
pub struct EncryptionSettings {
    /// `AH_ENCRYPTION_KEY`, identified by `AH_ENCRYPTION_KEY_ID` (default `k1`). Encrypts new
    /// secrets. Without it, storing credentials is refused.
    pub current: Option<EncryptionKey>,
    /// `AH_ENCRYPTION_PREVIOUS_KEYS`, as `id:base64,id:base64`. Only decrypt secrets written
    /// before a key rotation.
    pub previous: Vec<EncryptionKey>,
}

/// A 256-bit key and its identifier.
#[derive(Debug)]
pub struct EncryptionKey {
    pub id: String,
    pub bytes: SecretBox<[u8; 32]>,
}

/// Default ID of `AH_ENCRYPTION_KEY`.
pub const DEFAULT_ENCRYPTION_KEY_ID: &str = "k1";

const KEY_FORMAT: &str =
    "must be 32 random bytes encoded in base64, for example the output of openssl rand -base64 32";

/// Output format of log lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Human-readable, for local development.
    Pretty,
    /// One JSON object per line, for log collectors.
    Json,
}

impl FromStr for LogFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "pretty" => Ok(Self::Pretty),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "unknown log format {other:?}, expected \"pretty\" or \"json\""
            )),
        }
    }
}

/// Invalid or missing configuration. Messages never include secret values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable {0}")]
    Missing(&'static str),
    #[error("invalid value for {key}: {reason}")]
    Invalid { key: &'static str, reason: String },
}

impl ConfigError {
    fn invalid(key: &'static str, reason: impl fmt::Display) -> Self {
        Self::Invalid {
            key,
            reason: reason.to_string(),
        }
    }
}

/// Default log filter when neither `AH_LOG` nor `RUST_LOG` is set.
pub const DEFAULT_LOG_FILTER: &str = "info,sqlx=warn";

impl Settings {
    /// Loads settings from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Loads settings from an arbitrary key/value source. Used by tests and by `from_env`.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let env = Env { lookup };

        let server = ServerSettings {
            bind_address: env
                .parse_or("AH_BIND_ADDRESS", SocketAddr::from(([0, 0, 0, 0], 8080)))?,
            cors_allowed_origins: parse_origins(env.get("AH_CORS_ALLOWED_ORIGINS"))?,
            public_url: parse_public_url(env.get("AH_PUBLIC_URL"))?,
        };

        let url = env.required("DATABASE_URL")?;
        if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
            return Err(ConfigError::invalid(
                "DATABASE_URL",
                "expected a postgres:// or postgresql:// URL",
            ));
        }

        let database = DatabaseSettings {
            url: SecretString::from(url),
            max_connections: env.positive_or("AH_DATABASE_MAX_CONNECTIONS", 10)?,
            acquire_timeout: Duration::from_secs(u64::from(
                env.positive_or("AH_DATABASE_ACQUIRE_TIMEOUT_SECS", 5)?,
            )),
            connect_attempts: env.positive_or("AH_DATABASE_CONNECT_ATTEMPTS", 10)?,
            run_migrations: env.bool_or("AH_DATABASE_RUN_MIGRATIONS", true)?,
        };

        let telemetry = TelemetrySettings {
            log_filter: env
                .get("AH_LOG")
                .or_else(|| env.get("RUST_LOG"))
                .unwrap_or_else(|| DEFAULT_LOG_FILTER.to_owned()),
            log_format: env.parse_or("AH_LOG_FORMAT", LogFormat::Pretty)?,
        };

        let encryption = parse_encryption(&env)?;

        let sync = SyncConfig {
            enabled: env.bool_or("AH_SYNC_ENABLED", true)?,
            locale: parse_locale(env.get("AH_DEFAULT_LOCALE"))?,
        };

        let auth = AuthConfig {
            registration_open: env.bool_or("AH_REGISTRATION_OPEN", false)?,
            session_lifetime_days: env.positive_or("AH_SESSION_LIFETIME_DAYS", 30)?,
            session_idle_days: env.positive_or("AH_SESSION_IDLE_DAYS", 7)?,
            trust_forwarded_for: env.bool_or("AH_TRUST_FORWARDED_FOR", false)?,
        };
        if auth.session_idle_days > auth.session_lifetime_days {
            return Err(ConfigError::invalid(
                "AH_SESSION_IDLE_DAYS",
                "must not exceed AH_SESSION_LIFETIME_DAYS",
            ));
        }

        Ok(Self {
            server,
            database,
            telemetry,
            encryption,
            auth,
            sync,
        })
    }
}

/// Typed access to a key/value source. Values are trimmed; empty values count as unset.
struct Env<F> {
    lookup: F,
}

impl<F: Fn(&str) -> Option<String>> Env<F> {
    fn get(&self, key: &str) -> Option<String> {
        (self.lookup)(key)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    }

    fn required(&self, key: &'static str) -> Result<String, ConfigError> {
        self.get(key).ok_or(ConfigError::Missing(key))
    }

    fn parse_or<T>(&self, key: &'static str, default: T) -> Result<T, ConfigError>
    where
        T: FromStr,
        T::Err: fmt::Display,
    {
        match self.get(key) {
            None => Ok(default),
            Some(raw) => raw
                .parse::<T>()
                .map_err(|err| ConfigError::invalid(key, err)),
        }
    }

    fn positive_or(&self, key: &'static str, default: u32) -> Result<u32, ConfigError> {
        let value = self.parse_or(key, default)?;
        if value == 0 {
            return Err(ConfigError::invalid(key, "must be greater than zero"));
        }
        Ok(value)
    }

    fn bool_or(&self, key: &'static str, default: bool) -> Result<bool, ConfigError> {
        match self.get(key) {
            None => Ok(default),
            Some(raw) => match raw.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Ok(true),
                "false" | "0" | "no" | "off" => Ok(false),
                _ => Err(ConfigError::invalid(key, "expected true or false")),
            },
        }
    }
}

fn valid_key_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn parse_key(
    variable: &'static str,
    id: &str,
    encoded: &str,
) -> Result<EncryptionKey, ConfigError> {
    if !valid_key_id(id) {
        return Err(ConfigError::invalid(
            variable,
            "key IDs use 1 to 32 lowercase letters, digits or '-'",
        ));
    }
    let decoded = Zeroizing::new(
        BASE64
            .decode(encoded)
            .map_err(|_| ConfigError::invalid(variable, KEY_FORMAT))?,
    );
    if decoded.len() != 32 {
        return Err(ConfigError::invalid(variable, KEY_FORMAT));
    }
    let mut bytes = Box::new([0u8; 32]);
    bytes.copy_from_slice(&decoded);
    Ok(EncryptionKey {
        id: id.to_owned(),
        bytes: SecretBox::new(bytes),
    })
}

fn parse_encryption<F: Fn(&str) -> Option<String>>(
    env: &Env<F>,
) -> Result<EncryptionSettings, ConfigError> {
    let current_id = env
        .get("AH_ENCRYPTION_KEY_ID")
        .unwrap_or_else(|| DEFAULT_ENCRYPTION_KEY_ID.to_owned());
    let current = env
        .get("AH_ENCRYPTION_KEY")
        .map(|encoded| parse_key("AH_ENCRYPTION_KEY", &current_id, &encoded))
        .transpose()?;

    let mut previous = Vec::new();
    if let Some(raw) = env.get("AH_ENCRYPTION_PREVIOUS_KEYS") {
        if current.is_none() {
            return Err(ConfigError::invalid(
                "AH_ENCRYPTION_PREVIOUS_KEYS",
                "previous keys need a current AH_ENCRYPTION_KEY",
            ));
        }
        for entry in raw
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            let (id, encoded) = entry.split_once(':').ok_or_else(|| {
                ConfigError::invalid("AH_ENCRYPTION_PREVIOUS_KEYS", "expected id:base64 entries")
            })?;
            previous.push(parse_key(
                "AH_ENCRYPTION_PREVIOUS_KEYS",
                id.trim(),
                encoded.trim(),
            )?);
        }
    }

    let mut ids: Vec<&str> = current
        .iter()
        .chain(&previous)
        .map(|key| key.id.as_str())
        .collect();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(ConfigError::invalid(
            "AH_ENCRYPTION_PREVIOUS_KEYS",
            "every key needs a distinct ID",
        ));
    }

    Ok(EncryptionSettings { current, previous })
}

fn parse_locale(raw: Option<String>) -> Result<String, ConfigError> {
    let Some(locale) = raw
        .map(|raw| raw.trim().to_owned())
        .filter(|raw| !raw.is_empty())
    else {
        return Ok("en".to_owned());
    };
    let valid = locale.len() <= 35
        && locale.split(['-', '_']).all(|part| {
            !part.is_empty() && part.len() <= 8 && part.chars().all(|c| c.is_ascii_alphanumeric())
        });
    if valid {
        Ok(locale)
    } else {
        Err(ConfigError::invalid(
            "AH_DEFAULT_LOCALE",
            "expected a language tag such as en, it or pt-BR",
        ))
    }
}

fn parse_public_url(raw: Option<String>) -> Result<Option<url::Url>, ConfigError> {
    const KEY: &str = "AH_PUBLIC_URL";
    let Some(raw) = raw
        .map(|raw| raw.trim().to_owned())
        .filter(|raw| !raw.is_empty())
    else {
        return Ok(None);
    };
    let url =
        url::Url::parse(&raw).map_err(|_| ConfigError::invalid(KEY, "expected an absolute URL"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(ConfigError::invalid(
            KEY,
            "must be an http:// or https:// URL",
        ));
    }
    if url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ConfigError::invalid(
            KEY,
            "must not contain credentials, a query or a fragment",
        ));
    }
    Ok(Some(url))
}

fn parse_origins(raw: Option<String>) -> Result<Vec<String>, ConfigError> {
    const KEY: &str = "AH_CORS_ALLOWED_ORIGINS";
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };

    raw.split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(|origin| {
            if origin == "*" {
                Err(ConfigError::invalid(
                    KEY,
                    "wildcard origins are not allowed; list each origin explicitly",
                ))
            } else if !(origin.starts_with("http://") || origin.starts_with("https://")) {
                Err(ConfigError::invalid(
                    KEY,
                    format!("origin {origin:?} must start with http:// or https://"),
                ))
            } else if origin.ends_with('/') {
                Err(ConfigError::invalid(
                    KEY,
                    format!("origin {origin:?} must not end with '/'"),
                ))
            } else {
                Ok(origin.to_owned())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use secrecy::ExposeSecret;

    use super::*;

    const DB_URL: &str = "postgres://achievement_hub:s3cret-pa55@localhost:5432/achievement_hub";

    fn load(vars: &[(&str, &str)]) -> Result<Settings, ConfigError> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        Settings::from_lookup(|key: &str| map.get(key).cloned())
    }

    #[test]
    fn applies_defaults_when_only_the_database_url_is_set() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();

        assert_eq!(
            settings.server.bind_address,
            "0.0.0.0:8080".parse::<SocketAddr>().unwrap()
        );
        assert!(settings.server.cors_allowed_origins.is_empty());
        assert_eq!(settings.database.url.expose_secret(), DB_URL);
        assert_eq!(settings.database.max_connections, 10);
        assert_eq!(settings.database.acquire_timeout, Duration::from_secs(5));
        assert_eq!(settings.database.connect_attempts, 10);
        assert!(settings.database.run_migrations);
        assert_eq!(settings.telemetry.log_filter, DEFAULT_LOG_FILTER);
        assert_eq!(settings.telemetry.log_format, LogFormat::Pretty);
    }

    #[test]
    fn requires_a_database_url() {
        assert_eq!(load(&[]).unwrap_err(), ConfigError::Missing("DATABASE_URL"));
        assert_eq!(
            load(&[("DATABASE_URL", "   ")]).unwrap_err(),
            ConfigError::Missing("DATABASE_URL")
        );
    }

    #[test]
    fn rejects_non_postgres_urls_without_echoing_them() {
        let err = load(&[("DATABASE_URL", "mysql://user:hunter2@db/app")]).unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                key: "DATABASE_URL",
                ..
            }
        ));
        assert!(!err.to_string().contains("hunter2"));
    }

    #[test]
    fn never_prints_the_database_password() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();
        let debug = format!("{settings:?}");
        assert!(!debug.contains("s3cret-pa55"), "secret leaked: {debug}");
    }

    #[test]
    fn parses_overrides() {
        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            ("AH_BIND_ADDRESS", "127.0.0.1:9000"),
            ("AH_DATABASE_MAX_CONNECTIONS", "25"),
            ("AH_DATABASE_ACQUIRE_TIMEOUT_SECS", "3"),
            ("AH_DATABASE_CONNECT_ATTEMPTS", "2"),
            ("AH_DATABASE_RUN_MIGRATIONS", "off"),
            ("AH_LOG_FORMAT", "JSON"),
        ])
        .unwrap();

        assert_eq!(
            settings.server.bind_address,
            "127.0.0.1:9000".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(settings.database.max_connections, 25);
        assert_eq!(settings.database.acquire_timeout, Duration::from_secs(3));
        assert_eq!(settings.database.connect_attempts, 2);
        assert!(!settings.database.run_migrations);
        assert_eq!(settings.telemetry.log_format, LogFormat::Json);
    }

    #[test]
    fn reports_the_offending_key() {
        let cases = [
            ("AH_BIND_ADDRESS", "not-an-address"),
            ("AH_DATABASE_MAX_CONNECTIONS", "many"),
            ("AH_DATABASE_MAX_CONNECTIONS", "0"),
            ("AH_DATABASE_RUN_MIGRATIONS", "maybe"),
            ("AH_LOG_FORMAT", "xml"),
        ];
        for (key, value) in cases {
            let err = load(&[("DATABASE_URL", DB_URL), (key, value)]).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid { key: k, .. } if *k == key),
                "{key}={value} gave {err:?}"
            );
        }
    }

    #[test]
    fn ah_log_takes_precedence_over_rust_log() {
        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            ("RUST_LOG", "warn"),
            ("AH_LOG", "debug"),
        ])
        .unwrap();
        assert_eq!(settings.telemetry.log_filter, "debug");

        let settings = load(&[("DATABASE_URL", DB_URL), ("RUST_LOG", "warn")]).unwrap();
        assert_eq!(settings.telemetry.log_filter, "warn");
    }

    #[test]
    fn parses_cors_origins() {
        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            (
                "AH_CORS_ALLOWED_ORIGINS",
                " http://localhost:3000 , https://hub.example.org ,",
            ),
        ])
        .unwrap();
        assert_eq!(
            settings.server.cors_allowed_origins,
            vec!["http://localhost:3000", "https://hub.example.org"]
        );
    }

    const KEY_A: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const KEY_B: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";

    #[test]
    fn sync_defaults_to_enabled_in_english() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();
        assert_eq!(
            settings.sync,
            SyncConfig {
                enabled: true,
                locale: "en".into()
            }
        );
        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            ("AH_SYNC_ENABLED", "false"),
            ("AH_DEFAULT_LOCALE", "pt-BR"),
        ])
        .unwrap();
        assert!(!settings.sync.enabled);
        assert_eq!(settings.sync.locale, "pt-BR");
        assert!(load(&[("DATABASE_URL", DB_URL), ("AH_DEFAULT_LOCALE", "it; DROP")]).is_err());
    }

    #[test]
    fn the_public_url_is_optional_and_validated() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();
        assert_eq!(settings.server.public_url, None);

        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            ("AH_PUBLIC_URL", "http://localhost:3000"),
        ])
        .unwrap();
        assert_eq!(
            settings.server.public_url.map(|url| url.to_string()),
            Some("http://localhost:3000/".to_owned())
        );
        for invalid in [
            "localhost:3000",
            "ftp://example.org",
            "https://user:pw@example.org",
            "https://example.org/?a=1",
        ] {
            assert!(
                load(&[("DATABASE_URL", DB_URL), ("AH_PUBLIC_URL", invalid)]).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn auth_defaults_are_conservative() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();
        assert_eq!(
            settings.auth,
            AuthConfig {
                registration_open: false,
                session_lifetime_days: 30,
                session_idle_days: 7,
                trust_forwarded_for: false,
            }
        );
        assert!(
            load(&[
                ("DATABASE_URL", DB_URL),
                ("AH_SESSION_LIFETIME_DAYS", "3"),
                ("AH_SESSION_IDLE_DAYS", "7"),
            ])
            .is_err()
        );
    }

    #[test]
    fn encryption_is_optional() {
        let settings = load(&[("DATABASE_URL", DB_URL)]).unwrap();
        assert!(settings.encryption.current.is_none());
        assert!(settings.encryption.previous.is_empty());
    }

    #[test]
    fn parses_the_current_and_previous_keys() {
        let settings = load(&[
            ("DATABASE_URL", DB_URL),
            ("AH_ENCRYPTION_KEY", KEY_B),
            ("AH_ENCRYPTION_KEY_ID", "k2"),
            ("AH_ENCRYPTION_PREVIOUS_KEYS", &format!("k1:{KEY_A}")),
        ])
        .unwrap();
        let current = settings.encryption.current.unwrap();
        assert_eq!(current.id, "k2");
        assert_eq!(current.bytes.expose_secret()[0], 32);
        assert_eq!(settings.encryption.previous.len(), 1);
        assert_eq!(settings.encryption.previous[0].id, "k1");
        assert_eq!(
            settings.encryption.previous[0].bytes.expose_secret()[31],
            31
        );
    }

    #[test]
    fn rejects_bad_keys_without_echoing_them() {
        let cases = [
            vec![("AH_ENCRYPTION_KEY", "not base64!")],
            vec![("AH_ENCRYPTION_KEY", "c2hvcnQ=")],
            vec![
                ("AH_ENCRYPTION_KEY", KEY_A),
                ("AH_ENCRYPTION_KEY_ID", "Key One"),
            ],
            vec![("AH_ENCRYPTION_PREVIOUS_KEYS", "k0:c2hvcnQ=")],
            vec![
                ("AH_ENCRYPTION_KEY", KEY_A),
                (
                    "AH_ENCRYPTION_PREVIOUS_KEYS",
                    "k1:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
                ),
            ],
            vec![
                ("AH_ENCRYPTION_KEY", KEY_A),
                ("AH_ENCRYPTION_PREVIOUS_KEYS", "missing-colon"),
            ],
        ];
        for case in cases {
            let mut vars = vec![("DATABASE_URL", DB_URL)];
            vars.extend(case.iter().copied());
            let error = load(&vars).unwrap_err();
            assert!(matches!(error, ConfigError::Invalid { .. }), "{case:?}");
            assert!(!error.to_string().contains(KEY_A), "{error}");
        }
    }

    #[test]
    fn never_prints_encryption_keys() {
        let settings = load(&[("DATABASE_URL", DB_URL), ("AH_ENCRYPTION_KEY", KEY_A)]).unwrap();
        let debug = format!("{settings:?}");
        assert!(debug.contains("REDACTED"), "{debug}");
        assert!(!debug.contains("[0, 1, 2"), "{debug}");
    }

    #[test]
    fn rejects_unsafe_cors_origins() {
        for origin in ["*", "localhost:3000", "https://hub.example.org/"] {
            let result = load(&[
                ("DATABASE_URL", DB_URL),
                ("AH_CORS_ALLOWED_ORIGINS", origin),
            ]);
            assert!(result.is_err(), "{origin:?} should be rejected");
        }
    }
}
