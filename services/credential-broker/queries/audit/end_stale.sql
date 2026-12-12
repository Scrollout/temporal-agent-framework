-- Ends each 'pending' audit record older than the sweep age (spec 002, T095; P-AUDIT-03): outcome
-- 'unknown_result'. Returns the number of records it ended. Function end_stale_credential_uses
-- (migration 0006). $1 sweep age in seconds (SweepConfig.min_age).
SELECT end_stale_credential_uses($1) AS "ended!"
