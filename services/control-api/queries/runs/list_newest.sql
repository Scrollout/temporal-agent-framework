-- Lists runs of the owner set in app.owner_id (RLS hides other owners), newest first by id
-- (data-model.md Run.id: UUID v7, time-ordered; FR-007a). Keyset paging: only runs older than
-- the cursor run, so a run started between two pages does not shift the next page.
-- The owner_id predicate repeats the RLS rule, so the planner can use runs_owner_id_id_idx.
-- $1 owner_id, $2 cursor (UUID text of the last run of the previous page; NULL for the first
-- page), $3 row limit (the service asks for one row more than the page size to know if more
-- runs follow).
-- Timestamps are returned as UTC ISO 8601 text (API field createdAt).
SELECT
    id::text AS "id!",
    state,
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS "created_at!"
FROM runs
WHERE owner_id = $1::text
  AND ($2::text IS NULL OR id < $2::text::uuid)
ORDER BY id DESC
LIMIT $3::bigint
