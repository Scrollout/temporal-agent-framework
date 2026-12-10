-- Reads the stored chunks of a run after a sequence number, in seq order (FR-007: output so
-- far; SSE replay after Last-Event-ID). RLS returns nothing for another owner's run.
-- Uses the primary key (run_id, seq). $1 run id (UUID text), $2 after_seq (0 = from the start).
SELECT seq, text
FROM output_chunks
WHERE run_id = $1::text::uuid AND seq > $2::int4
ORDER BY seq
