//! The collection mappings bundled with AchievementHub, in `mappings/<provider>/<game>.json`.
//!
//! The files are compiled into the binary, so a release always carries the mappings it was
//! tested with. Format (`achievementhub.collection-mapping/v1`):
//!
//! ```json
//! {
//!   "schema": "achievementhub.collection-mapping/v1",
//!   "id": "spyro-reignited-trilogy",
//!   "version": "1.0.0",
//!   "status": "draft",
//!   "provider": "steam",
//!   "provider_game_id": "996580",
//!   "title": "Spyro Reignited Trilogy",
//!   "notes": "How the split was established.",
//!   "games": [{ "key": "spyro-the-dragon", "title": "Spyro the Dragon", "achievements": ["ACHIEVEMENT_2"] }]
//! }
//! ```

use ah_application::domain::{
    CollectionGame, CollectionMapping, ExternalAchievementId, ExternalGameId, MappingStatus,
    ProviderId,
};
use serde::Deserialize;

/// Format identifier of version 1.
pub const SCHEMA_V1: &str = "achievementhub.collection-mapping/v1";

/// The bundled files: path relative to `mappings/`, and content.
const BUNDLED: &[(&str, &str)] = &[
    (
        "steam/731490.json",
        include_str!("../../../mappings/steam/731490.json"),
    ),
    (
        "steam/996580.json",
        include_str!("../../../mappings/steam/996580.json"),
    ),
    (
        "steam/2552430.json",
        include_str!("../../../mappings/steam/2552430.json"),
    ),
    (
        "steam/2552440.json",
        include_str!("../../../mappings/steam/2552440.json"),
    ),
];

/// Why a mapping file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum MappingFileError {
    #[error("{file}: {message}")]
    Invalid { file: String, message: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MappingFile {
    schema: String,
    id: String,
    version: String,
    status: String,
    provider: String,
    provider_game_id: String,
    title: String,
    #[allow(dead_code)]
    notes: Option<String>,
    games: Vec<GameFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GameFile {
    key: String,
    title: String,
    achievements: Vec<String>,
}

/// Parses one mapping file. The structure is validated by the catalog.
pub fn parse(file: &str, content: &str) -> Result<CollectionMapping, MappingFileError> {
    let invalid = |message: String| MappingFileError::Invalid {
        file: file.to_owned(),
        message,
    };
    let raw: MappingFile =
        serde_json::from_str(content).map_err(|error| invalid(error.to_string()))?;
    if raw.schema != SCHEMA_V1 {
        return Err(invalid(format!("unknown schema {:?}", raw.schema)));
    }
    let status = raw
        .status
        .parse::<MappingStatus>()
        .map_err(|_| invalid(format!("unknown status {:?}", raw.status)))?;
    let provider = ProviderId::new(&raw.provider).map_err(|error| invalid(error.to_string()))?;
    let provider_game_id =
        ExternalGameId::new(&raw.provider_game_id).map_err(|error| invalid(error.to_string()))?;
    let games = raw
        .games
        .into_iter()
        .map(|game| {
            let achievements = game
                .achievements
                .iter()
                .map(ExternalAchievementId::new)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| invalid(error.to_string()))?;
            Ok(CollectionGame {
                key: game.key,
                title: game.title,
                achievements,
            })
        })
        .collect::<Result<Vec<_>, MappingFileError>>()?;
    Ok(CollectionMapping {
        id: raw.id,
        version: raw.version,
        status,
        provider,
        provider_game_id,
        title: raw.title,
        games,
    })
}

/// Every bundled mapping.
pub fn bundled() -> Result<Vec<CollectionMapping>, MappingFileError> {
    BUNDLED
        .iter()
        .map(|(file, content)| parse(file, content))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use ah_application::collections::CollectionCatalog;

    use super::*;

    #[test]
    fn every_bundled_mapping_is_valid_and_matches_its_file_name() {
        let mappings = bundled().unwrap();
        for ((file, _), mapping) in BUNDLED.iter().zip(&mappings) {
            assert_eq!(
                *file,
                format!("{}/{}.json", mapping.provider, mapping.provider_game_id),
                "a mapping lives in mappings/<provider>/<provider game ID>.json"
            );
        }
        let catalog = CollectionCatalog::new(mappings).unwrap();
        assert_eq!(catalog.len(), BUNDLED.len());
    }

    #[test]
    fn every_file_in_the_mappings_directory_is_bundled() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mappings");
        let mut files = BTreeSet::new();
        for provider in std::fs::read_dir(&root).unwrap() {
            let provider = provider.unwrap();
            if !provider.file_type().unwrap().is_dir() {
                continue;
            }
            for file in std::fs::read_dir(provider.path()).unwrap() {
                let name = file.unwrap().file_name().into_string().unwrap();
                if name.ends_with(".json") {
                    files.insert(format!(
                        "{}/{name}",
                        provider.file_name().into_string().unwrap()
                    ));
                }
            }
        }
        let bundled: BTreeSet<_> = BUNDLED.iter().map(|(file, _)| (*file).to_owned()).collect();
        assert_eq!(files, bundled, "add new mapping files to BUNDLED");
    }

    #[test]
    fn rejects_unknown_schemas_fields_and_statuses() {
        let valid = BUNDLED[0].1;
        assert!(parse("x", valid).is_ok());
        let other_schema = valid.replace(SCHEMA_V1, "achievementhub.collection-mapping/v9");
        assert!(parse("x", &other_schema).is_err());
        let typo = valid.replace("\"provider_game_id\"", "\"provider_gameid\"");
        assert!(parse("x", &typo).is_err());
        let status = valid.replace("\"confirmed\"", "\"maybe\"");
        assert!(parse("x", &status).is_err());
    }
}
