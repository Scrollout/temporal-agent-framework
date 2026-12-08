SELECT outcome, run_id FROM consume_run_token(decode($1, 'hex'))
