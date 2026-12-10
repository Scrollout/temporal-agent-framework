SELECT count(*) FROM pg_proc WHERE proname IN ('begin_credential_use', 'complete_credential_use') AND prosecdef
