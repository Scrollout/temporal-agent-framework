-- Moves a running run to a final state once (data-model.md Run.state, Run.ended_at; FR-005,
-- FR-006). Final states never change: no row is updated if the run already ended, is unknown,
-- or belongs to another owner. If no row is returned: read get.sql to tell these apart.
-- failure_reason is stored only with failed.
-- ended_at is clock_timestamp(), not now(): if an append holds the run row lock, this update
-- waits. now() is the transaction start, so ended_at could be before a chunk of that append
-- (probe P-CHUNK-01). clock_timestamp() is read when the row is updated, after the lock wait.
-- $1 id (UUID text), $2 state (completed | stopped | failed), $3 failure_reason (nullable).
UPDATE runs
SET
    state = $2,
    failure_reason = CASE WHEN $2 = 'failed' THEN $3 END,
    ended_at = clock_timestamp()
WHERE id = $1::text::uuid
  AND state = 'running'
  AND $2 IN ('completed', 'stopped', 'failed')
RETURNING id::text AS "id!"
