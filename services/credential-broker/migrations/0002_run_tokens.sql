-- Table run_tokens. Source: specs/001-tracer-bullet/data-model.md, "RunToken".
CREATE TABLE run_tokens (
    token_hash    bytea       PRIMARY KEY,           -- hash of the token; the token is not stored
    run_id        text        NOT NULL,
    expires_at    timestamptz NOT NULL,              -- lifetime comes from configuration
    revoked_at    timestamptz,                       -- set when the run ends
    request_limit integer     NOT NULL,              -- from configuration
    request_count integer     NOT NULL DEFAULT 0,
    -- SHA-256 digest: 32 bytes (research.md, R10).
    CONSTRAINT run_tokens_hash_length CHECK (octet_length(token_hash) = 32),
    CONSTRAINT run_tokens_run_id_not_empty CHECK (run_id <> ''),
    CONSTRAINT run_tokens_request_limit_positive CHECK (request_limit > 0),
    CONSTRAINT run_tokens_request_count_not_negative CHECK (request_count >= 0),
    -- Strict limit: consume_run_token counts in one atomic UPDATE.
    CONSTRAINT run_tokens_request_count_within_limit CHECK (request_count <= request_limit)
);

-- One active token per run. A revoked token does not block a new one.
CREATE UNIQUE INDEX run_tokens_active_run_id_idx ON run_tokens (run_id) WHERE revoked_at IS NULL;
-- Revoke by run id.
CREATE INDEX run_tokens_run_id_idx ON run_tokens (run_id);

ALTER TABLE run_tokens OWNER TO credential_broker_migrator;

-- Column-level security. No DELETE.
-- No SELECT on token_hash: the function below reads it as the table owner.
-- SELECT on run_id lets the service revoke by run id (UPDATE ... WHERE run_id = $1).
REVOKE ALL ON run_tokens FROM PUBLIC;
GRANT SELECT (run_id, expires_at, revoked_at, request_limit, request_count)
    ON run_tokens TO credential_broker_runtime;
GRANT INSERT ON run_tokens TO credential_broker_runtime;
-- request_count changes only through consume_run_token.
GRANT UPDATE (revoked_at) ON run_tokens TO credential_broker_runtime;

-- Token check and count in one atomic UPDATE (internal-contracts.md, section 3).
-- Returns true and adds 1 to request_count only if the token exists, is not expired, is not
-- revoked, and request_count is below request_limit. Otherwise returns false and changes nothing.
-- The row lock makes the limit strict under concurrent requests.
-- Returns a boolean only: never the hash or any other column.
-- SECURITY DEFINER: runs as the table owner. search_path is pinned against hijacking.
CREATE FUNCTION consume_run_token(token_hash bytea) RETURNS boolean
    LANGUAGE sql
    VOLATILE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    WITH consumed AS (
        UPDATE public.run_tokens AS t
        SET request_count = t.request_count + 1
        WHERE t.token_hash = consume_run_token.token_hash
          AND t.revoked_at IS NULL
          AND t.expires_at > pg_catalog.now()
          AND t.request_count < t.request_limit
        RETURNING true
    )
    SELECT EXISTS (SELECT 1 FROM consumed)
$$;

ALTER FUNCTION consume_run_token(bytea) OWNER TO credential_broker_migrator;
REVOKE EXECUTE ON FUNCTION consume_run_token(bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION consume_run_token(bytea) TO credential_broker_runtime;
