-- Milestone 3c: the synchronization queue.
--
-- One row per account with a queued or running synchronization. Workers claim due rows with
-- FOR UPDATE SKIP LOCKED, so PostgreSQL is the only moving part (no broker). A running row holds a
-- lease: if its worker dies, the lease expires and another claim picks the job up again. A row is
-- deleted when its job ends; the outcome is recorded in sync_runs.

CREATE TABLE sync_jobs (
    id                UUID        NOT NULL,
    gaming_account_id UUID        NOT NULL,
    trigger           TEXT        NOT NULL,
    status            TEXT        NOT NULL,
    attempts          INTEGER     NOT NULL DEFAULT 0,
    run_after         TIMESTAMPTZ NOT NULL,
    locked_until      TIMESTAMPTZ,
    last_error        TEXT,
    created_at        TIMESTAMPTZ NOT NULL,
    updated_at        TIMESTAMPTZ NOT NULL,
    CONSTRAINT pk_sync_jobs PRIMARY KEY (id),
    CONSTRAINT fk_sync_jobs_account FOREIGN KEY (gaming_account_id)
        REFERENCES gaming_accounts (id) ON DELETE CASCADE,
    -- One job per account: another "sync now" joins the existing job.
    CONSTRAINT uq_sync_jobs_account UNIQUE (gaming_account_id),
    CONSTRAINT ck_sync_jobs_trigger CHECK (trigger IN ('manual', 'scheduled')),
    CONSTRAINT ck_sync_jobs_status CHECK (status IN ('queued', 'running')),
    CONSTRAINT ck_sync_jobs_attempts CHECK (attempts >= 0),
    CONSTRAINT ck_sync_jobs_lease CHECK ((status = 'running') = (locked_until IS NOT NULL))
);

CREATE INDEX ix_sync_jobs_due ON sync_jobs (run_after);
