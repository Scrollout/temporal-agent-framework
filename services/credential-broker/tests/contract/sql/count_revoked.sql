SELECT count(*) FROM run_tokens WHERE run_id = $1 AND revoked_at IS NOT NULL
