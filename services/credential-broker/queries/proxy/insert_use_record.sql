-- Appends one audit record (CredentialUseRecord). No credential, token or body is stored.
-- $1 run_id, $2 upstream_status (NULL if none), $3 outcome.
INSERT INTO credential_use_records (run_id, at, upstream_status, outcome)
VALUES ($1, now(), $2, $3)
