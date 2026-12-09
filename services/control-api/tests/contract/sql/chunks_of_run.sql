SELECT owner_id, seq, text FROM output_chunks WHERE run_id = $1::uuid ORDER BY seq
