SELECT count(*) FROM pg_tables WHERE tablename IN ('runs', 'output_chunks') AND tableowner = current_user
