INSERT INTO runs (id, owner_id, prompt, state, created_at) VALUES ($1::uuid, $2, $3, 'running', now())
