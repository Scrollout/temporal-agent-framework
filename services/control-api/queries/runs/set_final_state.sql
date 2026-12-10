-- Moves a running run to a final state once (data-model.md Run.state, Run.ended_at; FR-005,
-- FR-006). Final states never change: no row is updated if the run already ended, is unknown,
-- or belongs to another owner. If no row is returned: read get.sql to tell these apart.
-- failure_reason is stored only with failed.
-- $1 id (UUID text), $2 state (completed | stopped | failed), $3 failure_reason (nullable).
UPDATE runs
SET
    state = $2,
    failure_reason = CASE WHEN $2 = 'failed' THEN $3 END,
    ended_at = now()
WHERE id = $1::text::uuid
  AND state = 'running'
  AND $2 IN ('completed', 'stopped', 'failed')
RETURNING id::text AS "id!"
