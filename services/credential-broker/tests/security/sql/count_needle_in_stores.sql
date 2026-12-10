SELECT (SELECT count(*) FROM credential_use_records r WHERE strpos(r::text, $1) > 0) + (SELECT count(*) FROM run_tokens t WHERE strpos(t::text, $1) > 0)
