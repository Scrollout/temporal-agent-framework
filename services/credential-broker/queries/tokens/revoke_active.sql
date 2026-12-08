-- Revokes the active token of a run. No row matches if there is none (idempotent).
UPDATE run_tokens SET revoked_at = now() WHERE run_id = $1 AND revoked_at IS NULL
