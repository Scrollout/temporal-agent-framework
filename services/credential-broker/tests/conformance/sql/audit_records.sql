-- Conformance test (spec 002, T028): the audit records of one run, oldest first. $1 run_id.
SELECT id, outcome FROM credential_use_records WHERE run_id = $1 ORDER BY id
