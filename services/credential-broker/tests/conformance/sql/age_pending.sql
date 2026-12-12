-- Conformance test (spec 002, T095): the model step `tick`. Each pending audit record of the trace
-- gets older by $2 seconds (as the admin; test only: `at` moves back, the model has ticks).
-- $1 run_id pattern of the trace's requests, $2 seconds.
UPDATE credential_use_records SET at = at - make_interval(secs => $2::float8)
WHERE run_id LIKE $1 AND outcome = 'pending'
