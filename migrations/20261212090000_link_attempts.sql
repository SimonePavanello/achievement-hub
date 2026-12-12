-- Milestone 3b: pending account links.
--
-- Linking with OpenID or OAuth is a round trip through the provider. Each attempt is stored here
-- with the hash of its single-use `state`, bound to the user who started it, and deleted when the
-- provider sends the browser back (or when it expires, after a few minutes).

CREATE TABLE link_attempts (
    id           UUID        NOT NULL,
    user_id      UUID        NOT NULL,
    provider_id  TEXT        NOT NULL,
    state_hash   BYTEA       NOT NULL,
    callback_url TEXT        NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    CONSTRAINT pk_link_attempts PRIMARY KEY (id),
    CONSTRAINT fk_link_attempts_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE,
    CONSTRAINT uq_link_attempts_state UNIQUE (state_hash),
    CONSTRAINT ck_link_attempts_state_hash CHECK (length(state_hash) = 32),
    CONSTRAINT ck_link_attempts_provider CHECK (provider_id ~ '^[a-z][a-z0-9-]*$'),
    CONSTRAINT ck_link_attempts_order CHECK (expires_at > created_at)
);

CREATE INDEX ix_link_attempts_expires ON link_attempts (expires_at);
