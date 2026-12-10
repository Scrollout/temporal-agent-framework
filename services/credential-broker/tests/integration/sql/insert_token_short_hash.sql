INSERT INTO run_tokens (token_hash, run_id, expires_at, request_limit, request_count) VALUES (decode($1, 'hex'), 'run-short', now() + interval '1 hour', 10, 0)
