-- Invariant probe of the control_api database (spec 002, FR-022).
-- Source: specs/002-formal-verification/data-model.md, "InvariantProbe".
--
-- invariant_violations(max_running, max_run_age_seconds) returns one row per probe property, in a
-- fixed order: (property_id, violations). violations is a count only. No row holds an owner, a
-- run id, a prompt, or any other record value.
--   P-LIMIT-01  owners with more 'running' runs than max_running (FR-007b)
--   P-CHUNK-01  chunks with created_at after the ended_at of their run (FR-005)
--   P-CHUNK-02  runs whose last_seq differs from the highest stored seq (0 if none)
--   P-REC-01    'running' runs older than max_run_age_seconds (reconciler, T121)
-- Rules that a constraint already enforces (e.g. runs_ended_at_matches_state) are left out.
--
-- Exception to ADR-0017 (recorded in ADR-0021): the function reads across owners. It runs as the
-- table owner control_api_migrator (SECURITY DEFINER). RLS is forced, so the table owner sees no
-- row without a policy: the two policies below let only the migrator role read, and only SELECT.
-- The runtime role gets EXECUTE on the function, never these policies.
--
-- Statement timeout (1 s): the service sets it per transaction before the call
-- (queries/invariants/statement_timeout.sql). A SET clause on the function does not bound the
-- statement that calls it.
-- A changed function gets a new name: old and new service versions call the same function
-- during a rollout.

-- Bounds of this migration only (SET LOCAL: until the end of its transaction).
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '30s';

CREATE POLICY runs_invariant_probe ON runs
    FOR SELECT TO control_api_migrator
    USING (true);
CREATE POLICY output_chunks_invariant_probe ON output_chunks
    FOR SELECT TO control_api_migrator
    USING (true);

CREATE FUNCTION invariant_violations(max_running integer, max_run_age_seconds integer)
    RETURNS TABLE (property_id text, violations bigint)
    LANGUAGE sql
    STABLE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
    SELECT probe.property_id, probe.violations
    FROM (
        SELECT 1 AS ord, 'P-LIMIT-01'::text AS property_id,
               (SELECT count(*)
                FROM (SELECT r.owner_id
                      FROM public.runs AS r
                      WHERE r.state = 'running'
                      GROUP BY r.owner_id
                      HAVING count(*) > invariant_violations.max_running) AS over_limit
               ) AS violations
        UNION ALL
        SELECT 2, 'P-CHUNK-01',
               (SELECT count(*)
                FROM public.output_chunks AS c
                JOIN public.runs AS r ON r.id = c.run_id
                WHERE r.ended_at IS NOT NULL
                  AND c.created_at > r.ended_at)
        UNION ALL
        SELECT 3, 'P-CHUNK-02',
               (SELECT count(*)
                FROM public.runs AS r
                WHERE r.last_seq <> coalesce((SELECT max(c.seq)
                                              FROM public.output_chunks AS c
                                              WHERE c.run_id = r.id), 0))
        UNION ALL
        SELECT 4, 'P-REC-01',
               (SELECT count(*)
                FROM public.runs AS r
                WHERE r.state = 'running'
                  AND r.created_at < pg_catalog.now()
                      - pg_catalog.make_interval(secs => invariant_violations.max_run_age_seconds))
    ) AS probe
    ORDER BY probe.ord
$$;

ALTER FUNCTION invariant_violations(integer, integer) OWNER TO control_api_migrator;
REVOKE EXECUTE ON FUNCTION invariant_violations(integer, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION invariant_violations(integer, integer) TO control_api_runtime;
