//! Instance settings that providers declare (for example `STEAM_WEB_API_KEY`), read from the
//! environment once at startup.

use std::collections::HashMap;
use std::fmt;

use ah_application::provider_config::InstanceSettingSource;
use secrecy::{ExposeSecret, SecretString};

/// Values of the declared instance settings. Only declared keys are read, so providers cannot
/// reach arbitrary environment variables.
pub struct EnvInstanceSettings {
    values: HashMap<String, SecretString>,
}

impl EnvInstanceSettings {
    /// Reads the given keys from the process environment.
    pub fn from_env<'a>(keys: impl IntoIterator<Item = &'a str>) -> Self {
        Self::from_lookup(keys, |key| std::env::var(key).ok())
    }

    /// Reads the given keys from any key/value source. Values are trimmed; empty values count
    /// as unset.
    pub fn from_lookup<'a>(
        keys: impl IntoIterator<Item = &'a str>,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let values = keys
            .into_iter()
            .filter_map(|key| {
                let value = lookup(key)?.trim().to_owned();
                (!value.is_empty()).then(|| (key.to_owned(), SecretString::from(value)))
            })
            .collect();
        Self { values }
    }
}

impl InstanceSettingSource for EnvInstanceSettings {
    fn get(&self, key: &str) -> Option<SecretString> {
        self.values
            .get(key)
            .map(|value| SecretString::from(value.expose_secret().to_owned()))
    }
}

impl fmt::Debug for EnvInstanceSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut keys: Vec<&String> = self.values.keys().collect();
        keys.sort();
        f.debug_struct("EnvInstanceSettings")
            .field("set", &keys)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> EnvInstanceSettings {
        EnvInstanceSettings::from_lookup(["STEAM_WEB_API_KEY", "RA_WEB_API_KEY"], |key| match key {
            "STEAM_WEB_API_KEY" => Some("  steam-secret  ".to_owned()),
            "RA_WEB_API_KEY" => Some("   ".to_owned()),
            "UNDECLARED" => Some("leak".to_owned()),
            _ => None,
        })
    }

    #[test]
    fn reads_declared_keys_only() {
        let settings = settings();
        assert_eq!(
            settings.get("STEAM_WEB_API_KEY").unwrap().expose_secret(),
            "steam-secret"
        );
        assert!(
            settings.get("RA_WEB_API_KEY").is_none(),
            "blank counts as unset"
        );
        assert!(settings.get("UNDECLARED").is_none());
    }

    #[test]
    fn debug_shows_names_not_values() {
        let debug = format!("{:?}", settings());
        assert_eq!(
            debug,
            r#"EnvInstanceSettings { set: ["STEAM_WEB_API_KEY"] }"#
        );
    }
}
