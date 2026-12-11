-- Counts per probe property (spec 002, FR-022; function invariant_violations, migration 0004).
-- Returns one row per property in a fixed order: property_id, violations. Counts only.
-- $1 max_running (CONTROL_API_MAX_RUNNING_RUNS), $2 max run age in seconds
-- (INVARIANT_MAX_RUN_AGE_SECONDS).
SELECT property_id AS "property_id!", violations AS "violations!"
FROM invariant_violations($1, $2)
