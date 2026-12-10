SELECT count(*) FROM run_tokens WHERE run_id = $1 AND token_hash = sha256(convert_to($2::text, 'UTF8'))
