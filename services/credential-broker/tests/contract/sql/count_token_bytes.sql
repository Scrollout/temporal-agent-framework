SELECT count(*) FROM run_tokens WHERE position(convert_to($1::text, 'UTF8') in token_hash) > 0
