-- Table output_chunks. Source: specs/001-tracer-bullet/data-model.md, "OutputChunk".
CREATE TABLE output_chunks (
    run_id     uuid        NOT NULL REFERENCES runs (id),
    owner_id   text        NOT NULL,                  -- RLS key
    seq        integer     NOT NULL,
    text       text        NOT NULL,
    created_at timestamptz NOT NULL,
    -- The primary key makes (run_id, seq) unique and serves reads in seq order.
    PRIMARY KEY (run_id, seq),
    CONSTRAINT output_chunks_owner_id_not_empty CHECK (owner_id <> ''),
    CONSTRAINT output_chunks_seq_starts_at_1 CHECK (seq >= 1)
);

ALTER TABLE output_chunks OWNER TO control_api_migrator;

ALTER TABLE output_chunks ENABLE ROW LEVEL SECURITY;
ALTER TABLE output_chunks FORCE ROW LEVEL SECURITY;
CREATE POLICY output_chunks_owner ON output_chunks
    FOR ALL TO control_api_runtime
    USING (owner_id = current_setting('app.owner_id', true))
    WITH CHECK (owner_id = current_setting('app.owner_id', true));

-- Append only: SELECT and INSERT. No UPDATE, no DELETE.
REVOKE ALL ON output_chunks FROM PUBLIC;
GRANT SELECT, INSERT ON output_chunks TO control_api_runtime;
