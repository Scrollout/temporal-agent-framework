-- Sets the final outcome of a 'pending' audit record; true if it changed one.
-- $1 id, $2 upstream_status (NULL if none), $3 outcome. Function complete_credential_use (migration 0004).
SELECT complete_credential_use($1, $2, $3) AS "done!"
