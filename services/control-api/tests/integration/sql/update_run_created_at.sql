UPDATE runs SET created_at = now() - interval '1 day' WHERE id = $1::uuid
