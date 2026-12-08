# Data Model: Tracer Bullet — End-to-End Run

**Feature**: [spec.md](spec.md) | **Date**: 2026-12-08

## Run (owner: control-api; source of truth for state: the run workflow)

| Field | Type | Rules |
| --- | --- | --- |
| id | string (UUID v7) | Unique; time-ordered, so "newest first" is a sort by id. Also the workflow ID suffix. |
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
| seq | integer | Starts at 1; strictly increasing per run; `(run_id, seq)` unique, so a replayed chunk is ignored (idempotent). |
| text | text | Part of the answer. |
| created_at | timestamp | |

- No chunk is accepted after the run reaches a final state (FR-005).

## RunToken (owner: credential-broker)

| Field | Type | Rules |
| --- | --- | --- |
| token_hash | bytes | Hash of the run-scoped token; the token itself is not stored. |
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
| outcome | enum | `forwarded`, `rejected_token`, `rejected_limit`, `upstream_error`. |

- No credential value and no request or response body is stored.

## Delegated credential (owner: credential-broker; not stored in a database)

- Held in a Kubernetes Secret mounted only into the broker.
- Configuration gives its type: `api_key` or `subscription_token`. In test and prod, the broker
  rejects `subscription_token` at startup (constitution, ADR-0002).
