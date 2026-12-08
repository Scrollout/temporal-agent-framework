SELECT count(*) FROM pg_proc WHERE proname = 'consume_run_token' AND prosecdef AND provolatile = 'v'
