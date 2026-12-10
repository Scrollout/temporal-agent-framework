-- Sets the owner for row-level security for the current transaction only (is_local = true).
-- Run it first in each transaction (data-model.md Run.owner_id, OutputChunk.owner_id).
-- $1 owner_id.
SELECT set_config('app.owner_id', $1, true) AS "owner_id!"
