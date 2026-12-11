-- Invariant probe of the credential_broker database (spec 002, FR-022).
-- Source: specs/002-formal-verification/data-model.md, "InvariantProbe".
--
-- invariant_violations(max_pending_age_seconds) returns one row per probe property, in a fixed
-- order: (property_id, violations). violations is a count only. No row holds a run id, a token
-- hash, or any other record value.
--   P-TOKEN-02  tokens with request_count > request_limit (defence in depth: the constraint
--               run_tokens_request_count_within_limit also blocks it), plus runs with more
--               'forwarded' records than the sum of the request limits of their tokens
--   P-AUDIT-03  'pending' records older than max_pending_age_seconds (T176: a use with an
--               unknown result)
--
-- SECURITY DEFINER: runs as the table owner credential_broker_migrator, so the runtime role
-- needs no SELECT on token_hash or on the audit table. The tables have no RLS.
--
-- Statement timeout (1 s): the service sets it per transaction before the call
-- (queries/invariants/statement_timeout.sql). A SET clause on the function does not bound the
-- statement that calls it.
-- A changed function gets a new name: old and new service versions call the same function
-- during a rollout.

-- Bounds of this migration only (SET LOCAL: until the end of its transaction).
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '30s';

CREATE FUNCTION invariant_violations(max_pending_age_seconds integer)
    RETURNS TABLE (property_id text, violations bigint)
    LANGUAGE sql
    STABLE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT probe.property_id, probe.violations
    FROM (
        SELECT 1 AS ord, 'P-TOKEN-02'::text AS property_id,
               (SELECT count(*)
                FROM public.run_tokens AS t
                WHERE t.request_count > t.request_limit)
               + (SELECT count(*)
                  FROM (SELECT f.run_id
                        FROM public.credential_use_records AS f
                        WHERE f.outcome = 'forwarded'
                        GROUP BY f.run_id
                        HAVING count(*) > (SELECT coalesce(sum(t.request_limit), 0)
                                           FROM public.run_tokens AS t
                                           WHERE t.run_id = f.run_id)) AS over_limit
                 ) AS violations
        UNION ALL
        SELECT 2, 'P-AUDIT-03',
               (SELECT count(*)
                FROM public.credential_use_records AS r
                WHERE r.outcome = 'pending'
                  AND r.at < pg_catalog.now()
                      - pg_catalog.make_interval(secs => invariant_violations.max_pending_age_seconds))
    ) AS probe
    ORDER BY probe.ord
$$;

ALTER FUNCTION invariant_violations(integer) OWNER TO credential_broker_migrator;
REVOKE EXECUTE ON FUNCTION invariant_violations(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION invariant_violations(integer) TO credential_broker_runtime;
