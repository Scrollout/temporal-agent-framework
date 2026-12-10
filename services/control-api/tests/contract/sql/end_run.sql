UPDATE runs SET state = $2, ended_at = now() WHERE id = $1::uuid
