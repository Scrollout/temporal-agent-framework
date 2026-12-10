-- Stores the hash of a new run token. Expiry is now() + the configured lifetime ($3, seconds).
-- Returns expires_at as UTC ISO 8601 text (API field `expiresAt`).
INSERT INTO run_tokens (token_hash, run_id, expires_at, request_limit)
VALUES ($1, $2, now() + make_interval(secs => $3::float8), $4)
RETURNING to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS "expires_at!"
