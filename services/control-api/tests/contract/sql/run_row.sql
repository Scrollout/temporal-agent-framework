SELECT owner_id, prompt, state FROM runs WHERE id = $1::uuid
