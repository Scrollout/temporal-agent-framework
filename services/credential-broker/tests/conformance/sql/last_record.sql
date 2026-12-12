-- Conformance test (spec 002, T079): the newest audit record of one run, if any. $1 run_id.
SELECT id, outcome FROM credential_use_records WHERE run_id = $1 ORDER BY id DESC LIMIT 1
