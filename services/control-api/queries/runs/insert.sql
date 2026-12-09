-- Creates a run in state running (data-model.md Run; FR-001). The service validates the prompt
-- and makes the UUID v7 id. RLS rejects an owner_id other than app.owner_id.
-- $1 id (UUID text), $2 owner_id, $3 prompt.
-- Timestamps are returned as UTC ISO 8601 text (API field createdAt).
INSERT INTO runs (id, owner_id, prompt, state, created_at)
VALUES ($1::text::uuid, $2, $3, 'running', now())
RETURNING
    id::text AS "id!",
    prompt,
    state,
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS "created_at!"
