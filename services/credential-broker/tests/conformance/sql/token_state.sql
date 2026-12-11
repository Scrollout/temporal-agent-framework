-- Conformance test (spec 002, T028): the observed state of one token. $1 token_hash.
SELECT revoked_at IS NOT NULL AS revoked, expires_at <= now() AS expired, request_count
FROM run_tokens
WHERE token_hash = $1
