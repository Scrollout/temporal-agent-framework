# Data Model: Tracer Bullet — End-to-End Run

**Feature**: [spec.md](spec.md) | **Date**: 2026-12-08

## Run (owner: control-api; source of truth for state: the run workflow)

| Field | Type | Rules |
| --- | --- | --- |
| id | string (UUID v7) | Unique; time-ordered, so "newest first" is a sort by id. Also the workflow ID suffix. |
| owner_id | string | Required. Set by the service from the request context; one fixed owner from configuration until sign-in exists. RLS key. |
| prompt | text | Required; not empty after trimming (FR-002); maximum length from configuration. |
| state | enum | `running`, `completed`, `stopped`, `failed` (FR-006). |
| failure_reason | text, nullable | Set only when `failed`; readable; never contains the credential. |
| created_at | timestamp | Set at start. |
| ended_at | timestamp, nullable | Set on the first transition to a final state. |
| last_seq | integer | Sequence number of the last stored output chunk. |

### State transitions

```text
(start) ──► running ──► completed
                │
                ├──► stopped   (user stop)
                └──► failed    (provider error, credential error, sandbox error)
```

- Final states never change.
- A stop on a final run changes nothing and returns the current state.
- Starting a run when the number of `running` runs equals the configured maximum is rejected
  (FR-007b).

## OutputChunk (owner: control-api)

| Field | Type | Rules |
| --- | --- | --- |
| run_id | Run.id | Foreign key. |
| owner_id | string | Same as the run's owner. RLS key. |
| seq | integer | Starts at 1; strictly increasing per run; `(run_id, seq)` unique, so a replayed chunk is ignored (idempotent). |
| text | text | Part of the answer. |
| created_at | timestamp | |

- No chunk is accepted after the run reaches a final state (FR-005).

## RunToken (owner: credential-broker)

| Field | Type | Rules |
| --- | --- | --- |
| token_hash | bytes | SHA-256 hash (32 bytes) of the run-scoped token; the token itself is not stored. |
| run_id | string | One active token per run. |
| expires_at | timestamp | Lifetime from configuration. |
| revoked_at | timestamp, nullable | Set when the run ends. |
| request_limit | integer | Maximum upstream requests per token, from configuration. |
| request_count | integer | |

## CredentialUseRecord (owner: credential-broker) — audit (FR-014)

| Field | Type | Rules |
| --- | --- | --- |
| id | integer | |
| run_id | string | |
| at | timestamp | |
| upstream_status | integer | HTTP status from the provider. |
| outcome | enum | `pending`, `forwarded`, `rejected_token`, `rejected_limit`, `upstream_error`, `client_error` (the client request body could not be read; no status), `unknown_result` (set by the audit sweeper on an old `pending` record; spec 002, T095). |

- No credential value and no request or response body is stored.
- The record is written as `pending` before the credential is forwarded (constitution I). It gets its final outcome once the result is known. A record that stays `pending` is a use with an unknown result. The audit sweeper ends it after the configured age with outcome `unknown_result` (spec 002, T095; P-AUDIT-03).

## Delegated credential (owner: credential-broker; not stored in a database)

- Held in a Kubernetes Secret mounted only into the broker.
- Configuration gives its type: `api_key` or `subscription_token`. In test and prod, the broker
  rejects `subscription_token` at startup (constitution, ADR-0002). It also rejects a credential
  with the subscription prefix `sk-ant-oat` under `api_key`, unless the subscription allow flag is set.
- Configuration (environment variables):
  - `BROKER_CREDENTIAL_KIND`: `api_key` or `subscription_token`.
  - `BROKER_CREDENTIAL_FILE`: path of the mounted Secret file; the value is never in an
    environment variable.
  - `BROKER_ALLOW_SUBSCRIPTION_TOKEN`: absent or `false` → `subscription_token` is rejected at
    startup; only `true` allows it. Set `true` only in the dev overlay.

## Data ownership and access control

### Service level

- Each service owns its database: `control_api` (Run, OutputChunk), `credential_broker`
  (RunToken, CredentialUseRecord). No service has a role in another service's database.

### Roles per database

| Role | Rights |
| --- | --- |
| `<db>_migrator` | Owns the schema; used only by the migration Job. |
| `<db>_runtime` | Used by the service. Least privilege (below). `NOBYPASSRLS`; not the table owner. |

### Row-level security (RLS)

- `Run` and `OutputChunk` have RLS enabled and forced.
- Policy: a row is visible and writable only if `owner_id = current_setting('app.owner_id')`.
- The service sets `app.owner_id` per transaction from the request context. Without it, the
  session sees no rows.
- The ingest path (agent-runtime → control-api) carries the run's owner from the workflow input
  and sets it the same way.

### Column-level security (CLS)

| Table | `<db>_runtime` rights |
| --- | --- |
| Run | `SELECT` all columns; `INSERT` (id, owner_id, prompt, state, created_at); `UPDATE` (state, failure_reason, ended_at, last_seq) only |
| OutputChunk | `SELECT`, `INSERT`; no `UPDATE`, no `DELETE` |
| RunToken | `INSERT`; `UPDATE` (revoked_at) only; no `SELECT` on `token_hash` — the token check is the `SECURITY DEFINER` function `consume_run_token(token_hash)`: it checks and counts in one step and returns `(outcome, run_id)` with outcome `ok`, `rejected_limit` (valid token at its limit; `run_id` set) or `rejected_token` (unknown, expired, or revoked; `run_id` NULL), never the hash; `request_count` never exceeds `request_limit` |
| CredentialUseRecord | `INSERT` only; no `UPDATE`, no `DELETE` (append-only audit). The `SECURITY DEFINER` functions `begin_credential_use(run_id)` (writes a `pending` record, returns its id) and `complete_credential_use(id, upstream_status, outcome)` (sets the final outcome of a `pending` record once; never changes a final record) do the audit-before-use steps |

### Tests

- A session with owner A sees 0 rows of owner B (Run, OutputChunk).
- A session without `app.owner_id` sees 0 rows.
- Forbidden column updates and audit updates or deletes fail.
- The runtime role cannot read `token_hash`.
