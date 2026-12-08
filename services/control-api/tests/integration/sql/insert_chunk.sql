INSERT INTO output_chunks (run_id, owner_id, seq, text, created_at) VALUES ($1::uuid, $2, $3::int, $4, now())
