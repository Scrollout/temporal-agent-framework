-- Counts the running runs of the owner set in app.owner_id (RLS hides other owners), for the
-- configured maximum (FR-007b). Uses index runs_owner_running_idx.
SELECT count(*) AS "running!" FROM runs WHERE state = 'running'
