-- Lists the running runs of the owner set in app.owner_id (RLS hides other owners) that were
-- created more than $1 seconds ago, oldest first (T121). The reconciler starts the workflow of
-- each one again (idempotent workflow ID), so a run whose workflow never started still ends.
-- Uses index runs_owner_running_idx.
-- $1 minimum age in seconds.
SELECT
    id::text AS "id!",
    prompt
FROM runs
WHERE state = 'running'
  AND created_at < now() - make_interval(secs => $1::double precision)
ORDER BY id
