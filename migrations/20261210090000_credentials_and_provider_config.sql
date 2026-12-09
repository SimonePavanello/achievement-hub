-- Milestone 2c: encrypted credentials of gaming accounts and instance-level provider settings.

-- A gaming account's credential (for example a user's own RetroAchievements web API key or an
-- OAuth refresh token), stored only as AES-256-GCM ciphertext together with the ID of the key
-- that encrypted it. Gaming account passwords are never stored.
ALTER TABLE gaming_accounts
    ADD COLUMN credential_ciphertext BYTEA,
    ADD COLUMN credential_key_id     TEXT,
    ADD CONSTRAINT ck_gaming_accounts_credential
        CHECK ((credential_ciphertext IS NULL) = (credential_key_id IS NULL));

-- Settings an operator changed for one provider. Missing rows and NULL columns mean "use the
-- provider's defaults". Secrets (instance API keys) are not stored here: they come from the
-- environment.
CREATE TABLE provider_configurations (
    provider_id               TEXT        NOT NULL,
    enabled                   BOOLEAN     NOT NULL DEFAULT TRUE,
    sync_interval_minutes     INTEGER,
    rate_limit_max_requests   INTEGER,
    rate_limit_window_seconds INTEGER,
    rate_limit_daily_cap      INTEGER,
    updated_at                TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT pk_provider_configurations PRIMARY KEY (provider_id),
    CONSTRAINT ck_provider_configurations_provider CHECK (provider_id ~ '^[a-z][a-z0-9-]*$'),
    CONSTRAINT ck_provider_configurations_interval CHECK (sync_interval_minutes >= 15),
    CONSTRAINT ck_provider_configurations_rate_limit CHECK (
        (rate_limit_max_requests IS NULL) = (rate_limit_window_seconds IS NULL)
        AND (rate_limit_daily_cap IS NULL OR rate_limit_max_requests IS NOT NULL)
        AND rate_limit_max_requests > 0
        AND rate_limit_window_seconds > 0
        AND rate_limit_daily_cap > 0
    )
);
