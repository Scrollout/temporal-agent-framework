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
-- Always returns exactly one row (outcome, run_id):
--   ('ok', run_id)             token exists, is not expired, is not revoked, and request_count is
--                              below request_limit: request_count is increased by 1.
--   ('rejected_limit', run_id) token is valid but request_count has reached request_limit: no change.
--   ('rejected_token', NULL)   token is unknown, expired, or revoked: no change.
-- The conditional UPDATE is the only counting step. Its row lock makes the limit strict under
-- concurrent requests. Only if it updates nothing, a second read classifies the rejection.
-- Never returns the hash or any other column.
-- SECURITY DEFINER: runs as the table owner. search_path is pinned against hijacking.
CREATE FUNCTION consume_run_token(token_hash bytea) RETURNS TABLE (outcome text, run_id text)
    LANGUAGE plpgsql
    VOLATILE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
#variable_conflict use_column
DECLARE
    found_run_id text;
BEGIN
    UPDATE public.run_tokens AS t
    SET request_count = t.request_count + 1
    WHERE t.token_hash = consume_run_token.token_hash
      AND t.revoked_at IS NULL
      AND t.expires_at > pg_catalog.now()
      AND t.request_count < t.request_limit
    RETURNING t.run_id INTO found_run_id;
    IF FOUND THEN
        RETURN QUERY SELECT 'ok'::text, found_run_id;
        RETURN;
    END IF;

    -- Not counted. At the limit (and otherwise valid)?
    SELECT t.run_id INTO found_run_id
    FROM public.run_tokens AS t
    WHERE t.token_hash = consume_run_token.token_hash
      AND t.revoked_at IS NULL
      AND t.expires_at > pg_catalog.now();
    IF FOUND THEN
        RETURN QUERY SELECT 'rejected_limit'::text, found_run_id;
    ELSE
        RETURN QUERY SELECT 'rejected_token'::text, NULL::text;
    END IF;
END
$$;

ALTER FUNCTION consume_run_token(bytea) OWNER TO credential_broker_migrator;
REVOKE EXECUTE ON FUNCTION consume_run_token(bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION consume_run_token(bytea) TO credential_broker_runtime;
