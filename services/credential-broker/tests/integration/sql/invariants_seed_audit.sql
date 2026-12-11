INSERT INTO credential_use_records (run_id, at, upstream_status, outcome) VALUES ($1, now() - make_interval(secs => $2::float8), CASE WHEN $3 = 'pending' THEN NULL ELSE 200 END, $3)
