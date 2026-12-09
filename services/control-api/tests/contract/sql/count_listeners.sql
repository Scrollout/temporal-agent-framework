SELECT count(*)::bigint FROM pg_stat_activity WHERE datname = $1 AND query ILIKE 'LISTEN %'
