-- Writes a 'pending' audit record before the credential is used (T176); returns its id.
-- $1 run_id. Function begin_credential_use (migration 0004).
SELECT begin_credential_use($1) AS "id!"
