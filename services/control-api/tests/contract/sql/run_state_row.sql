SELECT state, failure_reason, ended_at::text AS ended_at, last_seq FROM runs WHERE id = $1::uuid
