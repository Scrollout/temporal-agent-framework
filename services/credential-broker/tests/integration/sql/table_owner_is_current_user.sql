SELECT count(*) FROM pg_tables WHERE tablename IN ('run_tokens', 'credential_use_records') AND tableowner = current_user
