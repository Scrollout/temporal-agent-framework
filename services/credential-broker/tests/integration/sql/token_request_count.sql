SELECT request_count::bigint FROM run_tokens WHERE token_hash = decode($1, 'hex')
