-- Counts per probe property (spec 002, FR-022; function invariant_violations, migration 0005).
-- Returns one row per property in a fixed order: property_id, violations. Counts only.
-- $1 maximum age of a 'pending' audit record in seconds (INVARIANT_MAX_PENDING_AGE_SECONDS).
SELECT property_id AS "property_id!", violations AS "violations!"
FROM invariant_violations($1)
