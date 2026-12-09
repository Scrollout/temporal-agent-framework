-- Wakes the open event streams of one run (research.md R5 "Live fan-out"). Run it inside the
-- transaction that stored chunks or a final state: PostgreSQL delivers the notification only
-- at commit, so a listener reads the new rows after it wakes.
-- The notification carries no data; each listener reads through its own RLS-scoped session.
-- $1 channel (per run, made by the service: "run_" + 32 lowercase hex digits of the run id).
SELECT count(*) AS "sent!"
FROM (SELECT pg_notify($1::text, '')) AS notification
