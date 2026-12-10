-- Serializes run starts of one owner until the transaction ends, so "count running, then insert"
-- cannot exceed the configured maximum when two starts arrive together (FR-007b).
-- Order in one transaction: session/set_owner.sql, this lock, count_running.sql, insert.sql.
-- $1 owner_id.
SELECT 1 AS "locked!"
FROM pg_advisory_xact_lock(hashtextextended('control-api/run-start/' || $1::text, 0))
