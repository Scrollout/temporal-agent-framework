-- Checks and counts a run token in one atomic step (function consume_run_token, migration 0002).
-- Returns one row: outcome = ok | rejected_limit | rejected_token; run_id is NULL for rejected_token.
SELECT outcome AS "outcome!", run_id FROM consume_run_token($1)
