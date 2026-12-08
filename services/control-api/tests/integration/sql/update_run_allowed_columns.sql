UPDATE runs SET state = 'failed', failure_reason = 'sandbox error', ended_at = now(), last_seq = 1 WHERE id = $1::uuid
