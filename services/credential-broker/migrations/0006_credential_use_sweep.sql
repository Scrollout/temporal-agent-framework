-- Audit sweeper (spec 002, T095; property P-AUDIT-03: no audit record stays 'pending' longer than
-- the configured age).
-- Source: specs/001-tracer-bullet/data-model.md, "CredentialUseRecord";
-- services/credential-broker/verification/run_tokens.qnt (`sweep`).
--
-- A 'pending' record is a credential use with an unknown result (migration 0004): the broker
-- stopped, or the completion failed, after the upstream call. The broker sweeper
-- (internal/sweep.rs) ends each 'pending' record older than its sweep age with the final outcome
-- 'unknown_result'. The use stays on record; only the open state ends.
--
-- The runtime role keeps INSERT only on the table. The SECURITY DEFINER function
-- end_stale_credential_uses does the one change: 'pending' to 'unknown_result'. It never changes
-- a final record (P-AUDIT-02), and complete_credential_use (migration 0004) never changes a swept
-- record, because it changes 'pending' records only.

-- Bounds of this migration only (SET LOCAL: until the end of its transaction).
SET LOCAL lock_timeout = '5s';
SET LOCAL statement_timeout = '30s';

-- The new outcome. NOT VALID: the existing rows are not scanned; each of them has an outcome of
-- the old list, which the new list contains. New and changed rows are checked.
-- The drop removes no guarantee: the same transaction adds the wider check (Squawk ban-drop-constraint).
-- squawk-ignore ban-drop-constraint
ALTER TABLE credential_use_records DROP CONSTRAINT credential_use_records_outcome_valid;
ALTER TABLE credential_use_records ADD CONSTRAINT credential_use_records_outcome_valid
    CHECK (outcome IN ('pending', 'forwarded', 'rejected_token', 'rejected_limit',
                       'upstream_error', 'client_error', 'unknown_result')) NOT VALID;

-- Ends each 'pending' record older than min_age_seconds: outcome 'unknown_result', status NULL.
-- Returns the number of records it ended. One UPDATE: under READ COMMITTED a concurrent
-- completion either commits first (the record is final and the WHERE clause skips it) or waits
-- and then changes nothing (its WHERE clause asks for 'pending').
CREATE FUNCTION end_stale_credential_uses(min_age_seconds integer) RETURNS bigint
    LANGUAGE plpgsql
    VOLATILE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    ended bigint;
BEGIN
    UPDATE public.credential_use_records AS r
    SET outcome = 'unknown_result'
    WHERE r.outcome = 'pending'
      AND r.at < pg_catalog.now()
          - pg_catalog.make_interval(secs => end_stale_credential_uses.min_age_seconds);
    GET DIAGNOSTICS ended = ROW_COUNT;
    RETURN ended;
END
$$;

ALTER FUNCTION end_stale_credential_uses(integer) OWNER TO credential_broker_migrator;
REVOKE EXECUTE ON FUNCTION end_stale_credential_uses(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION end_stale_credential_uses(integer) TO credential_broker_runtime;
