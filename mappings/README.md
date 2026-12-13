# Collection mappings

Some provider games are bundles: *Spyro Reignited Trilogy* is one Steam application that contains
three games, and *Kingdom Hearts HD 1.5+2.5 ReMIX* contains four. Providers report one achievement
list for the whole bundle. A **collection mapping** splits it into the games it contains, so each
game gets its own progress and completion.

The files in this directory are compiled into AchievementHub. My Games keeps a collection as one
entry ("Collection · 3 games"); its page lists the games and their achievements.

## Format

One JSON file per provider game: `<provider>/<provider game ID>.json`.

```json
{
  "schema": "achievementhub.collection-mapping/v1",
  "id": "spyro-reignited-trilogy",
  "version": "1.0.0",
  "status": "draft",
  "provider": "steam",
  "provider_game_id": "996580",
  "title": "Spyro Reignited Trilogy",
  "notes": "How the split was established.",
  "games": [
    {
      "key": "spyro-the-dragon",
      "title": "Spyro the Dragon",
      "achievements": ["ACHIEVEMENT_2", "ACHIEVEMENT_3"]
    }
  ]
}
```

* `id` and `games[].key`: lowercase letters, digits and dashes. `other` is reserved.
* `version`: semantic version of the mapping. Raise it when the assignments change.
* `status`: `draft` when the split was inferred from the achievement list and nobody reviewed it
  yet, `confirmed` when the provider states the split itself or a person checked it. The interface
  tells users when a split is a draft.
* `achievements`: the provider's **achievement IDs** (Steam API names), never display names, so a
  mapping survives renames and translations.
* At least two games; every game has a title and at least one achievement.

When AchievementHub starts, it validates every mapping. A file with an unknown schema, an unknown
field, a duplicate key or an achievement assigned twice stops the start-up, and the tests catch it
first. Achievements that no game claims are listed as "other achievements" of the collection,
never dropped. Mapped achievements the provider no longer lists are counted as stale.

## Bundled mappings

| File | Collection | Games | Status |
|------|------------|-------|--------|
| `steam/731490.json` | Crash Bandicoot N. Sane Trilogy | Crash Bandicoot, Crash Bandicoot 2, Crash Bandicoot 3 | confirmed: Steam prefixes every name with C1, C2 or C3 |
| `steam/996580.json` | Spyro Reignited Trilogy | Spyro the Dragon, Spyro 2, Spyro: Year of the Dragon | draft |
| `steam/2552430.json` | KINGDOM HEARTS HD 1.5+2.5 ReMIX | Kingdom Hearts Final Mix, Re:Chain of Memories, Kingdom Hearts II Final Mix, Birth by Sleep Final Mix | draft |
| `steam/2552440.json` | KINGDOM HEARTS HD 2.8 Final Chapter Prologue | Dream Drop Distance HD, 0.2 Birth by Sleep (4 shared record achievements stay unassigned) | draft |

The drafts were built from the Steam achievement schema (API names, display order, and the levels
and characters each description names). The `notes` field of each file says how. Halo: The Master
Chief Collection is not mapped yet: its API names are numbered pages, not games.

## Adding or correcting a mapping

1. Take the achievement IDs from the provider's official API (for Steam,
   `ISteamUserStats/GetSchemaForGame`). Do not copy lists from third-party sites.
2. Write the file and add it to `BUNDLED` in `crates/infrastructure/src/collections.rs`; a test
   fails while a file in this directory is not bundled.
3. Leave doubtful achievements unassigned instead of guessing: they stay visible as "other
   achievements".
4. Run `scripts/check.ps1` and open a pull request that explains how the split was established.

User mappings, overrides, import and export are planned for Milestone 6.
