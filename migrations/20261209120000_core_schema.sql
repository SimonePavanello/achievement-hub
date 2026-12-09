-- Core schema (Milestone 2b): users, linked gaming accounts, the provider game catalog,
-- achievements, unlocks, per-game progress and synchronization history.
--
-- Conventions (see migrations/README.md):
-- * Provider identifiers are TEXT. No column is shaped after a specific provider; adapter
--   extras go to provider_metadata (JSONB) and are never interpreted by the core.
-- * Optional provider data is NULL. Whether NULL means "unavailable" or "unsupported" is decided
--   by the provider's capabilities when the row is read back (Field::resolve).
-- * Constraint and index names are explicit (pk_, fk_, uq_, ck_, ix_).

-- Users ----------------------------------------------------------------------------------------

CREATE TABLE users (
    id            UUID        NOT NULL,
    email         TEXT        NOT NULL,
    display_name  TEXT        NOT NULL,
    -- Argon2id PHC string, set by account management (Milestone 2d).
    password_hash TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    disabled_at   TIMESTAMPTZ,
    CONSTRAINT pk_users PRIMARY KEY (id),
    CONSTRAINT ck_users_email CHECK (position('@' IN email) > 1 AND length(email) <= 254),
    CONSTRAINT ck_users_display_name CHECK (char_length(btrim(display_name)) BETWEEN 1 AND 64)
);

CREATE UNIQUE INDEX uq_users_email ON users (lower(email));

-- Linked gaming accounts -------------------------------------------------------------------------

CREATE TABLE gaming_accounts (
    id                  UUID        NOT NULL,
    user_id             UUID        NOT NULL,
    provider_id         TEXT        NOT NULL,
    external_account_id TEXT        NOT NULL,
    display_name        TEXT,
    avatar_url          TEXT,
    profile_url         TEXT,
    ownership           TEXT        NOT NULL,
    status              TEXT        NOT NULL DEFAULT 'active',
    linked_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_synced_at      TIMESTAMPTZ,
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_gaming_accounts PRIMARY KEY (id),
    CONSTRAINT fk_gaming_accounts_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE,
    CONSTRAINT uq_gaming_accounts_link UNIQUE (user_id, provider_id, external_account_id),
    CONSTRAINT ck_gaming_accounts_provider CHECK (provider_id ~ '^[a-z][a-z0-9-]*$'),
    CONSTRAINT ck_gaming_accounts_external_id CHECK (length(external_account_id) BETWEEN 1 AND 256),
    CONSTRAINT ck_gaming_accounts_ownership CHECK (ownership IN ('verified', 'public_profile')),
    CONSTRAINT ck_gaming_accounts_status CHECK (status IN ('active', 'needs_attention', 'disabled'))
);

CREATE INDEX ix_gaming_accounts_user ON gaming_accounts (user_id);

-- Catalog: canonical games and games as each provider knows them ---------------------------------

CREATE TABLE games (
    id               UUID        NOT NULL,
    title            TEXT        NOT NULL,
    normalized_title TEXT        NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_games PRIMARY KEY (id),
    CONSTRAINT ck_games_normalized_title CHECK (length(normalized_title) > 0)
);

CREATE INDEX ix_games_normalized_title ON games (normalized_title);

CREATE TABLE provider_games (
    id                UUID        NOT NULL,
    provider_id       TEXT        NOT NULL,
    external_game_id  TEXT        NOT NULL,
    title             TEXT        NOT NULL,
    platform          TEXT,
    icon_url          TEXT,
    cover_url         TEXT,
    game_id           UUID,
    game_link_source  TEXT,
    provider_metadata JSONB       NOT NULL DEFAULT '{}'::jsonb,
    schema_synced_at  TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_provider_games PRIMARY KEY (id),
    CONSTRAINT uq_provider_games_external UNIQUE (provider_id, external_game_id),
    CONSTRAINT fk_provider_games_game FOREIGN KEY (game_id) REFERENCES games (id) ON DELETE SET NULL,
    CONSTRAINT ck_provider_games_provider CHECK (provider_id ~ '^[a-z][a-z0-9-]*$'),
    CONSTRAINT ck_provider_games_external_id CHECK (length(external_game_id) BETWEEN 1 AND 256),
    CONSTRAINT ck_provider_games_link CHECK ((game_id IS NULL) = (game_link_source IS NULL)),
    CONSTRAINT ck_provider_games_link_source
        CHECK (game_link_source IN ('identifier', 'suggestion_accepted', 'manual'))
);

CREATE INDEX ix_provider_games_game ON provider_games (game_id) WHERE game_id IS NOT NULL;

-- Achievements: definitions per provider game, shared by every account ---------------------------

CREATE TABLE achievements (
    id                      UUID             NOT NULL,
    provider_game_id        UUID             NOT NULL,
    external_achievement_id TEXT             NOT NULL,
    name                    TEXT,
    description             TEXT,
    icon_url                TEXT,
    locked_icon_url         TEXT,
    is_secret               BOOLEAN,
    -- A provider-namespaced metric (for example retroachievements:points) and its value.
    score_kind              TEXT,
    score_value             BIGINT,
    trophy_grade            TEXT,
    category                TEXT,
    global_unlock_rate      DOUBLE PRECISION,
    display_order           INTEGER,
    provider_metadata       JSONB            NOT NULL DEFAULT '{}'::jsonb,
    -- Set when the provider stops listing the achievement; unlocks are kept as history.
    removed_at              TIMESTAMPTZ,
    created_at              TIMESTAMPTZ      NOT NULL DEFAULT now(),
    updated_at              TIMESTAMPTZ      NOT NULL DEFAULT now(),
    CONSTRAINT pk_achievements PRIMARY KEY (id),
    CONSTRAINT fk_achievements_provider_game FOREIGN KEY (provider_game_id)
        REFERENCES provider_games (id) ON DELETE CASCADE,
    CONSTRAINT uq_achievements_external UNIQUE (provider_game_id, external_achievement_id),
    CONSTRAINT ck_achievements_external_id CHECK (length(external_achievement_id) BETWEEN 1 AND 256),
    CONSTRAINT ck_achievements_score CHECK ((score_kind IS NULL) = (score_value IS NULL)),
    CONSTRAINT ck_achievements_score_value CHECK (score_value >= 0),
    CONSTRAINT ck_achievements_trophy_grade
        CHECK (trophy_grade IN ('bronze', 'silver', 'gold', 'platinum')),
    CONSTRAINT ck_achievements_category
        CHECK (category IN ('progression', 'win_condition', 'missable')),
    CONSTRAINT ck_achievements_unlock_rate CHECK (global_unlock_rate BETWEEN 0 AND 100),
    CONSTRAINT ck_achievements_display_order CHECK (display_order >= 0)
);

-- Unlocks: a row means "unlocked". Locked is derived (in the schema, no row). ---------------------

CREATE TABLE user_achievements (
    gaming_account_id UUID        NOT NULL,
    achievement_id    UUID        NOT NULL,
    variant           TEXT        NOT NULL,
    -- NULL: unlocked, but the provider does not say when.
    unlocked_at       TIMESTAMPTZ,
    recorded_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_user_achievements PRIMARY KEY (gaming_account_id, achievement_id, variant),
    CONSTRAINT fk_user_achievements_account FOREIGN KEY (gaming_account_id)
        REFERENCES gaming_accounts (id) ON DELETE CASCADE,
    CONSTRAINT fk_user_achievements_achievement FOREIGN KEY (achievement_id)
        REFERENCES achievements (id) ON DELETE CASCADE,
    CONSTRAINT ck_user_achievements_variant CHECK (variant IN ('standard', 'hardcore'))
);

CREATE INDEX ix_user_achievements_recent
    ON user_achievements (gaming_account_id, unlocked_at DESC NULLS LAST);
CREATE INDEX ix_user_achievements_achievement ON user_achievements (achievement_id);

-- Per-account, per-game progress -----------------------------------------------------------------

CREATE TABLE game_progress (
    gaming_account_id UUID        NOT NULL,
    provider_game_id  UUID        NOT NULL,
    playtime_minutes  BIGINT,
    last_played_at    TIMESTAMPTZ,
    -- NULL until the game's achievements were synchronized for this account.
    synced_at         TIMESTAMPTZ,
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_game_progress PRIMARY KEY (gaming_account_id, provider_game_id),
    CONSTRAINT fk_game_progress_account FOREIGN KEY (gaming_account_id)
        REFERENCES gaming_accounts (id) ON DELETE CASCADE,
    CONSTRAINT fk_game_progress_provider_game FOREIGN KEY (provider_game_id)
        REFERENCES provider_games (id) ON DELETE CASCADE,
    CONSTRAINT ck_game_progress_playtime CHECK (playtime_minutes >= 0)
);

CREATE INDEX ix_game_progress_provider_game ON game_progress (provider_game_id);

-- Synchronization history ------------------------------------------------------------------------

CREATE TABLE sync_runs (
    id                    UUID        NOT NULL,
    gaming_account_id     UUID        NOT NULL,
    trigger               TEXT        NOT NULL,
    mode                  TEXT        NOT NULL,
    status                TEXT        NOT NULL,
    started_at            TIMESTAMPTZ NOT NULL,
    finished_at           TIMESTAMPTZ,
    games_synced          INTEGER     NOT NULL DEFAULT 0,
    achievements_upserted INTEGER     NOT NULL DEFAULT 0,
    unlocks_recorded      INTEGER     NOT NULL DEFAULT 0,
    api_calls             INTEGER     NOT NULL DEFAULT 0,
    error_kind            TEXT,
    error_message         TEXT,
    CONSTRAINT pk_sync_runs PRIMARY KEY (id),
    CONSTRAINT fk_sync_runs_account FOREIGN KEY (gaming_account_id)
        REFERENCES gaming_accounts (id) ON DELETE CASCADE,
    CONSTRAINT ck_sync_runs_trigger CHECK (trigger IN ('manual', 'scheduled')),
    CONSTRAINT ck_sync_runs_mode CHECK (mode IN ('full', 'incremental')),
    CONSTRAINT ck_sync_runs_status
        CHECK (status IN ('running', 'succeeded', 'partial', 'failed', 'cancelled')),
    CONSTRAINT ck_sync_runs_finished CHECK ((status = 'running') = (finished_at IS NULL)),
    CONSTRAINT ck_sync_runs_order CHECK (finished_at IS NULL OR finished_at >= started_at),
    CONSTRAINT ck_sync_runs_counters CHECK (
        games_synced >= 0 AND achievements_upserted >= 0 AND unlocks_recorded >= 0 AND api_calls >= 0
    ),
    CONSTRAINT ck_sync_runs_error CHECK ((error_kind IS NULL) = (error_message IS NULL))
);

CREATE INDEX ix_sync_runs_account_started ON sync_runs (gaming_account_id, started_at DESC);

-- At most one running synchronization per account: a second "sync now" cannot start in parallel.
CREATE UNIQUE INDEX uq_sync_runs_one_running ON sync_runs (gaming_account_id) WHERE status = 'running';
