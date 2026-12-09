-- Appends a batch of output chunks to a running run in one statement (data-model.md
-- OutputChunk; FR-003, FR-005).
-- - Idempotent: a seq stored before is ignored; a seq twice in the batch keeps the first text.
-- - Locks the run row, so a final state cannot be written between the check and the insert.
-- - last_seq becomes the highest stored seq and never goes down (Run.last_seq).
-- - owner_id is copied from the run; RLS limits the run to app.owner_id.
-- $1 run id (UUID text), $2 seqs (int4[]), $3 texts (text[], same order and length as $2).
-- The service rejects seq < 1 before the call; the table CHECK also rejects it.
-- Result: running = false if the run is unknown, foreign, or ended (nothing stored; read
-- runs/get.sql to tell 404 from 409); inserted = number of new chunks.
WITH run AS (
    SELECT id, owner_id
    FROM runs
    WHERE id = $1::text::uuid AND state = 'running'
    FOR UPDATE
),
items AS (
    SELECT DISTINCT ON (item.seq) item.seq, item.text
    FROM unnest($2::int4[], $3::text[]) WITH ORDINALITY AS item (seq, text, ord)
    ORDER BY item.seq, item.ord
),
inserted AS (
    INSERT INTO output_chunks (run_id, owner_id, seq, text, created_at)
    SELECT run.id, run.owner_id, items.seq, items.text, now()
    FROM run CROSS JOIN items
    ON CONFLICT (run_id, seq) DO NOTHING
    RETURNING seq
),
advanced AS (
    UPDATE runs
    SET last_seq = greatest(runs.last_seq, (SELECT max(inserted.seq) FROM inserted))
    WHERE runs.id = (SELECT run.id FROM run)
      AND EXISTS (SELECT 1 FROM inserted)
    RETURNING runs.last_seq
)
SELECT
    EXISTS (SELECT 1 FROM run) AS "running!",
    (SELECT count(*) FROM inserted) AS "inserted!"
