-- Milestone 2d: user roles, signed-in sessions and the audit log.

-- The first registered user becomes an admin; everybody else is a member.
ALTER TABLE users
    ADD COLUMN role TEXT NOT NULL DEFAULT 'member',
    ADD CONSTRAINT ck_users_role CHECK (role IN ('admin', 'member'));

-- Sessions are identified by an opaque random token. Only its SHA-256 hash is stored, so a copy
-- of the database cannot be used to sign in.
CREATE TABLE sessions (
    id           UUID        NOT NULL,
    user_id      UUID        NOT NULL,
    token_hash   BYTEA       NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL,
    last_seen_at TIMESTAMPTZ NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    ip           TEXT,
    user_agent   TEXT,
    CONSTRAINT pk_sessions PRIMARY KEY (id),
    CONSTRAINT fk_sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE,
    CONSTRAINT uq_sessions_token_hash UNIQUE (token_hash),
    CONSTRAINT ck_sessions_token_hash CHECK (length(token_hash) = 32),
    CONSTRAINT ck_sessions_order CHECK (last_seen_at >= created_at AND expires_at > created_at)
);

CREATE INDEX ix_sessions_user ON sessions (user_id);
CREATE INDEX ix_sessions_expires ON sessions (expires_at);

-- Security-relevant actions. Never contains passwords, tokens or keys.
CREATE TABLE audit_log (
    id            UUID        NOT NULL,
    occurred_at   TIMESTAMPTZ NOT NULL,
    action        TEXT        NOT NULL,
    actor_user_id UUID,
    target_type   TEXT,
    target_id     TEXT,
    ip            TEXT,
    user_agent    TEXT,
    metadata      JSONB       NOT NULL DEFAULT '{}'::jsonb,
    CONSTRAINT pk_audit_log PRIMARY KEY (id),
    CONSTRAINT fk_audit_log_actor FOREIGN KEY (actor_user_id) REFERENCES users (id) ON DELETE SET NULL,
    CONSTRAINT ck_audit_log_action CHECK (action ~ '^[a-z_]+\.[a-z_]+$'),
    CONSTRAINT ck_audit_log_target CHECK ((target_type IS NULL) = (target_id IS NULL))
);

CREATE INDEX ix_audit_log_occurred ON audit_log (occurred_at DESC);
CREATE INDEX ix_audit_log_actor ON audit_log (actor_user_id, occurred_at DESC);
