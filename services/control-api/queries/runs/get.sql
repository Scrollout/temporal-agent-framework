-- Reads one run of the owner set in app.owner_id. No row if the run is unknown or belongs to
-- another owner (RLS). $1 id (UUID text).
-- Timestamps are returned as UTC ISO 8601 text (API fields createdAt, endedAt).
SELECT
    id::text AS "id!",
    prompt,
    state,
    failure_reason,
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS "created_at!",
    to_char(ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS ended_at,
    last_seq
FROM runs
WHERE id = $1::text::uuid
