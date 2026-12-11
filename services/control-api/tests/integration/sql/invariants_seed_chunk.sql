INSERT INTO output_chunks (run_id, owner_id, seq, text, created_at) VALUES ($1::uuid, $2, $3::int, 'chunk text', now() - make_interval(secs => $4::float8))
