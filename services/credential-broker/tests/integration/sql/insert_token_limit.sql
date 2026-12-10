INSERT INTO run_tokens (token_hash, run_id, expires_at, request_limit, request_count) VALUES (decode($1, 'hex'), $2, now() + interval '1 hour', $3::int, 0)
