//! Explicit availability semantics for data that comes from gaming providers.

use serde::{Deserialize, Serialize};

/// A provider-sourced value, with an explicit reason whenever the value is missing.
///
/// Providers expose very different data. Steam has no achievement points; RetroAchievements has no
/// hidden achievements; some unlocks have no timestamp. AchievementHub never fills such gaps with
/// defaults (`0`, `""`, the Unix epoch). Every optional piece of provider data is a `Field`, so
/// statistics and the UI can tell *why* a value is absent.
///
/// Serialized form (adjacently tagged):
///
/// ```json
/// { "status": "available", "value": 25 }
/// { "status": "unsupported" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum Field<T> {
    /// The provider supplied a value.
    Available(T),
    /// The provider supports this field and the item was synchronized, but the provider has no
    /// value for this particular item (for example a hidden achievement whose description is
    /// withheld, or an unlock recorded before the provider stored timestamps).
    Unavailable,
    /// The provider never exposes this kind of data (for example achievement points on Steam).
    Unsupported,
    /// The provider supports this field, but it has not been synchronized yet.
    NotSynced,
}

impl<T> Field<T> {
    /// Rebuilds the semantic state from what is stored: whether the provider supports the field
    /// (its declared capabilities), whether the item has been synchronized, and the stored value.
    ///
    /// A provider's declared capabilities take precedence: a value for an unsupported field is
    /// treated as [`Field::Unsupported`], because the adapter contract forbids returning it.
    pub fn resolve(supported: bool, synced: bool, value: Option<T>) -> Self {
        if !supported {
            return Field::Unsupported;
        }
        match value {
            Some(value) => Field::Available(value),
            None if synced => Field::Unavailable,
            None => Field::NotSynced,
        }
    }

    /// Wraps a value from a provider response in which the field is supported:
    /// `Some` becomes [`Field::Available`], `None` becomes [`Field::Unavailable`].
    pub fn from_option(value: Option<T>) -> Self {
        value.map_or(Field::Unavailable, Field::Available)
    }

    /// Returns `true` if a value is present.
    pub fn is_available(&self) -> bool {
        matches!(self, Field::Available(_))
    }

    /// Returns a reference to the value, if present.
    pub fn value(&self) -> Option<&T> {
        match self {
            Field::Available(value) => Some(value),
            _ => None,
        }
    }

    /// Consumes the field and returns the value, if present.
    pub fn into_value(self) -> Option<T> {
        match self {
            Field::Available(value) => Some(value),
            _ => None,
        }
    }

    /// Transforms the value, preserving the reason when it is missing.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Field<U> {
        match self {
            Field::Available(value) => Field::Available(f(value)),
            Field::Unavailable => Field::Unavailable,
            Field::Unsupported => Field::Unsupported,
            Field::NotSynced => Field::NotSynced,
        }
    }
}

impl<T> Default for Field<T> {
    /// Nothing is known before the first synchronization.
    fn default() -> Self {
        Field::NotSynced
    }
}

#[cfg(test)]
mod tests {
    use super::Field;
    use serde_json::json;

    #[test]
    fn resolve_distinguishes_all_missing_states() {
        assert_eq!(Field::resolve(false, true, Some(10)), Field::Unsupported);
        assert_eq!(
            Field::<u32>::resolve(false, false, None),
            Field::Unsupported
        );
        assert_eq!(Field::<u32>::resolve(true, false, None), Field::NotSynced);
        assert_eq!(Field::<u32>::resolve(true, true, None), Field::Unavailable);
        assert_eq!(Field::resolve(true, true, Some(10)), Field::Available(10));
    }

    #[test]
    fn from_option_never_invents_values() {
        assert_eq!(Field::from_option(Some("desc")), Field::Available("desc"));
        assert_eq!(Field::<&str>::from_option(None), Field::Unavailable);
    }

    #[test]
    fn default_is_not_synced() {
        assert_eq!(Field::<u64>::default(), Field::NotSynced);
    }

    #[test]
    fn accessors_only_expose_available_values() {
        let available = Field::Available(5);
        assert!(available.is_available());
        assert_eq!(available.value(), Some(&5));
        assert_eq!(available.into_value(), Some(5));

        for missing in [
            Field::<i32>::Unavailable,
            Field::Unsupported,
            Field::NotSynced,
        ] {
            assert!(!missing.is_available());
            assert_eq!(missing.value(), None);
            assert_eq!(missing.into_value(), None);
        }
    }

    #[test]
    fn map_preserves_the_reason_for_missing_values() {
        assert_eq!(Field::Available(2).map(|v| v * 10), Field::Available(20));
        assert_eq!(
            Field::<i32>::Unavailable.map(|v| v * 10),
            Field::Unavailable
        );
        assert_eq!(
            Field::<i32>::Unsupported.map(|v| v * 10),
            Field::Unsupported
        );
        assert_eq!(Field::<i32>::NotSynced.map(|v| v * 10), Field::NotSynced);
    }

    #[test]
    fn serializes_with_explicit_status() {
        assert_eq!(
            serde_json::to_value(Field::Available(25)).unwrap(),
            json!({ "status": "available", "value": 25 })
        );
        assert_eq!(
            serde_json::to_value(Field::<u32>::Unsupported).unwrap(),
            json!({ "status": "unsupported" })
        );
        assert_eq!(
            serde_json::to_value(Field::<u32>::NotSynced).unwrap(),
            json!({ "status": "not_synced" })
        );
    }

    #[test]
    fn deserializes_round_trip() {
        for field in [
            Field::Available("hidden".to_owned()),
            Field::Unavailable,
            Field::Unsupported,
            Field::NotSynced,
        ] {
            let json = serde_json::to_string(&field).unwrap();
            let back: Field<String> = serde_json::from_str(&json).unwrap();
            assert_eq!(back, field);
        }
    }
}
