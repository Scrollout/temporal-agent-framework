-- Table credential_use_records (audit, FR-014).
-- Source: specs/001-tracer-bullet/data-model.md, "CredentialUseRecord".
-- No credential value and no request or response body is stored.
CREATE TABLE credential_use_records (
    id              integer     GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id          text        NOT NULL,
    at              timestamptz NOT NULL,
    upstream_status integer,                         -- HTTP status from the provider; NULL if none
    outcome         text        NOT NULL,
    CONSTRAINT credential_use_records_run_id_not_empty CHECK (run_id <> ''),
    CONSTRAINT credential_use_records_upstream_status_range
        CHECK (upstream_status IS NULL OR upstream_status BETWEEN 100 AND 599),
    CONSTRAINT credential_use_records_outcome_valid
        CHECK (outcome IN ('forwarded', 'rejected_token', 'rejected_limit', 'upstream_error',
                           'client_error')),
    -- A forwarded request always has a provider status.
    CONSTRAINT credential_use_records_forwarded_has_status
        CHECK (outcome <> 'forwarded' OR upstream_status IS NOT NULL)
);

-- Audit lookup per run, in time order.
CREATE INDEX credential_use_records_run_id_at_idx ON credential_use_records (run_id, at);

ALTER TABLE credential_use_records OWNER TO credential_broker_migrator;

-- Append only: INSERT, plus USAGE on the id sequence. No SELECT, UPDATE, DELETE, TRUNCATE.
REVOKE ALL ON credential_use_records FROM PUBLIC;
GRANT INSERT (run_id, at, upstream_status, outcome) ON credential_use_records
    TO credential_broker_runtime;
REVOKE ALL ON SEQUENCE credential_use_records_id_seq FROM PUBLIC;
GRANT USAGE ON SEQUENCE credential_use_records_id_seq TO credential_broker_runtime;
