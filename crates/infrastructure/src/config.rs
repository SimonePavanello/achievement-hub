//! Configuration loaded from environment variables.
//!
//! Every setting has a documented default except `DATABASE_URL`. Secrets are wrapped in
//! [`SecretString`] so they never appear in `Debug` output or logs, and error messages never echo
//! secret values. See `.env.example` for the full list of variables.

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;
use std::time::Duration;

use secrecy::SecretString;

/// Complete runtime configuration of the API process.
#[derive(Debug)]
pub struct Settings {
    pub server: ServerSettings,
    pub database: DatabaseSettings,
    pub telemetry: TelemetrySettings,
}

/// HTTP server settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    /// `AH_BIND_ADDRESS`, default `0.0.0.0:8080`.
    pub bind_address: SocketAddr,
    /// `AH_CORS_ALLOWED_ORIGINS`, comma-separated, default empty (no cross-origin access).
    /// The web UI talks to the API server-side, so CORS is only needed for other clients.
    pub cors_allowed_origins: Vec<String>,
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

        Ok(Self {
            server,
            database,
            telemetry,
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
