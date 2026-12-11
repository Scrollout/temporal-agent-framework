-- Conformance test (spec 002, T028): the model step `expire`. The token expires now (test only;
-- the runtime role cannot change expires_at). $1 token_hash.
UPDATE run_tokens SET expires_at = now() - interval '1 second' WHERE token_hash = $1
