-- Table runs. Source: specs/001-tracer-bullet/data-model.md, "Run".
CREATE TABLE runs (
    id             uuid        PRIMARY KEY,           -- UUID v7: sort by id = newest first
    owner_id       text        NOT NULL,              -- RLS key
    prompt         text        NOT NULL,
    state          text        NOT NULL,
    failure_reason text,
    created_at     timestamptz NOT NULL,
    ended_at       timestamptz,
    last_seq       integer     NOT NULL DEFAULT 0,
    -- Maximum prompt length comes from configuration: the service checks it.
    CONSTRAINT runs_owner_id_not_empty CHECK (owner_id <> ''),
    CONSTRAINT runs_prompt_not_blank CHECK (btrim(prompt) <> ''),
    CONSTRAINT runs_state_valid CHECK (state IN ('running', 'completed', 'stopped', 'failed')),
    CONSTRAINT runs_failure_reason_only_failed CHECK (failure_reason IS NULL OR state = 'failed'),
    CONSTRAINT runs_ended_at_matches_state CHECK ((state = 'running') = (ended_at IS NULL)),
    CONSTRAINT runs_last_seq_not_negative CHECK (last_seq >= 0)
);

-- List per owner, newest first, cursor on id.
CREATE INDEX runs_owner_id_id_idx ON runs (owner_id, id DESC);
-- Count running runs per owner (concurrency limit, FR-007b).
CREATE INDEX runs_owner_running_idx ON runs (owner_id) WHERE state = 'running';

ALTER TABLE runs OWNER TO control_api_migrator;

-- Row-level security: owner_id must equal app.owner_id.
-- If the setting is missing: current_setting returns NULL, so no row matches and no write passes.
ALTER TABLE runs ENABLE ROW LEVEL SECURITY;
ALTER TABLE runs FORCE ROW LEVEL SECURITY;
CREATE POLICY runs_owner ON runs
    FOR ALL TO control_api_runtime
    USING (owner_id = current_setting('app.owner_id', true))
    WITH CHECK (owner_id = current_setting('app.owner_id', true));

-- Column-level security. No DELETE.
REVOKE ALL ON runs FROM PUBLIC;
GRANT SELECT ON runs TO control_api_runtime;
GRANT INSERT (id, owner_id, prompt, state, created_at) ON runs TO control_api_runtime;
GRANT UPDATE (state, failure_reason, ended_at, last_seq) ON runs TO control_api_runtime;
