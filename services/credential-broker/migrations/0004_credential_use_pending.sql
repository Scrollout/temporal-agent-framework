-- Audit before use (T176, constitution I, FR-014).
-- Source: specs/001-tracer-bullet/data-model.md, "CredentialUseRecord".
--
-- The proxy writes the record before it sends the credential upstream, with outcome 'pending'.
-- When the result is known, it sets the final outcome and status once. A record that stays
-- 'pending' is a use with an unknown result (e.g. the broker stopped, or the second write failed).
--
-- The runtime role keeps INSERT only on the table (no SELECT, UPDATE, DELETE). Two
-- SECURITY DEFINER functions do the two steps; the second one can only finish a 'pending'
-- record, so a final record is never changed.

ALTER TABLE credential_use_records DROP CONSTRAINT credential_use_records_outcome_valid;
ALTER TABLE credential_use_records ADD CONSTRAINT credential_use_records_outcome_valid
    CHECK (outcome IN ('pending', 'forwarded', 'rejected_token', 'rejected_limit',
                       'upstream_error', 'client_error'));

-- Writes a 'pending' record (NULL status) and returns its id.
-- SECURITY DEFINER: runs as the table owner, so the runtime role needs no SELECT for the id.
CREATE FUNCTION begin_credential_use(run_id text) RETURNS integer
    LANGUAGE plpgsql
    VOLATILE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
DECLARE
    new_id integer;
BEGIN
    INSERT INTO public.credential_use_records (run_id, at, upstream_status, outcome)
    VALUES (begin_credential_use.run_id, pg_catalog.now(), NULL, 'pending')
    RETURNING id INTO new_id;
    RETURN new_id;
END
$$;

-- Sets the final outcome and status of a 'pending' record. Returns true if it changed one.
-- Only the final proxy outcomes are accepted; rejections are written directly with INSERT.
-- A record that is not 'pending' (already final) is never changed.
CREATE FUNCTION complete_credential_use(id integer, upstream_status integer, outcome text)
    RETURNS boolean
    LANGUAGE plpgsql
    VOLATILE
    SECURITY DEFINER
    SET search_path = pg_catalog, public
AS $$
BEGIN
    IF complete_credential_use.outcome NOT IN ('forwarded', 'upstream_error', 'client_error') THEN
        RETURN false;
    END IF;
    UPDATE public.credential_use_records AS r
    SET upstream_status = complete_credential_use.upstream_status,
        outcome = complete_credential_use.outcome
    WHERE r.id = complete_credential_use.id
      AND r.outcome = 'pending';
    RETURN FOUND;
END
$$;

ALTER FUNCTION begin_credential_use(text) OWNER TO credential_broker_migrator;
ALTER FUNCTION complete_credential_use(integer, integer, text) OWNER TO credential_broker_migrator;
REVOKE EXECUTE ON FUNCTION begin_credential_use(text) FROM PUBLIC;
REVOKE EXECUTE ON FUNCTION complete_credential_use(integer, integer, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION begin_credential_use(text) TO credential_broker_runtime;
GRANT EXECUTE ON FUNCTION complete_credential_use(integer, integer, text) TO credential_broker_runtime;
