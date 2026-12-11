SELECT count(*) AS late FROM output_chunks AS c JOIN runs AS r ON r.id = c.run_id WHERE r.ended_at IS NOT NULL AND c.created_at > r.ended_at
