---
type: Architecture Decision
title: "ADR-0017: Data ownership, row-level security, and column-level security"
description: "Each service owns its own PostgreSQL database; inside it a migrator role owns the schema, a least-privilege runtime role uses it, row-level security on owner_id scopes runs and output per owner, and column-level grants limit writes, make audit append-only, and hide token hashes."
tags: [adr, data, postgresql, security, rls, cls, ownership]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T13:00:00Z" }
sources:
  - id: constitution
    resource: "repository file .specify/memory/constitution.md, Principle IX, at commit e9c45ff (outside the bundle)"
    title: "Project constitution v3.0.0"
  - id: research-r10
    resource: "repository file specs/001-tracer-bullet/research.md, R10, at commit e9c45ff (outside the bundle)"
    title: "Research R10: Storage"
  - id: data-model
    resource: "repository file specs/001-tracer-bullet/data-model.md, section Data ownership and access control, at commit e9c45ff (outside the bundle)"
    title: "Data model: data ownership and access control"
  - id: control-api-migrations
    resource: "repository directory services/control-api/migrations/ (0001_roles.sql, 0002_runs.sql, 0003_output_chunks.sql) at commit e9c45ff (outside the bundle)"
    title: "control-api migrations"
  - id: broker-migrations
    resource: "repository directory services/credential-broker/migrations/ (0001_roles.sql, 0002_run_tokens.sql, 0003_credential_use_records.sql) at commit e9c45ff (outside the bundle)"
    title: "credential-broker migrations"
  - id: access-control-tests
    resource: "repository files services/control-api/tests/integration/access_control.rs and services/credential-broker/tests/integration/access_control.rs at commit e9c45ff (outside the bundle)"
    title: "Access control integration tests"
---

Each service owns its own PostgreSQL database. Inside each database, a migrator role owns the
schema and a least-privilege runtime role uses it. Row-level security (RLS) on `owner_id` scopes
runs and output per owner. Column-level grants (CLS) limit writes, make the audit append-only,
and hide token hashes.

## Context

Slices must not share private code, data stores, or execution queues
([ADR-0006](adr-0006-modular-vertical-slices.md)).[^constitution] All services use PostgreSQL
([ADR-0011](adr-0011-postgresql-and-pinned-versions.md)). There is no sign-in yet; until it
exists, one fixed owner comes from configuration.[^research-r10] Adding ownership after sign-in
would change the schema and every query, so it is built now.[^research-r10]

## Decision

### Ownership per service

* `control_api` holds runs and output chunks. `credential_broker` holds run tokens and credential
  use records. Temporal has its own databases.[^research-r10]
* No service has a role in the database of another service.[^data-model]
* In this feature one PostgreSQL server per environment hosts all databases.[^research-r10]
* The delegated credential is not in a database. It is a Kubernetes Secret mounted only into the
  broker.[^data-model]

### Roles

| Role | Rights |
| --- | --- |
| `<db>_migrator` | Owns the schema. Used only by the migration Job. |
| `<db>_runtime` | Used by the service. Least privilege, `NOBYPASSRLS`, not the table owner. |

* Both are `NOLOGIN` group roles with no password in the migrations.[^control-api-migrations][^broker-migrations]
* Two login users per database: `<db>` (member of `<db>_migrator`, for migrations) and `<db>_app`
  (member of `<db>_runtime`, for the service). The service never uses the migration login,
  because that login owns the tables and could delete rows.[^research-r10]
* `PUBLIC` has no rights on the database, and no `CREATE` on schema `public`.[^control-api-migrations][^broker-migrations]

### Row-level security

* `runs` and `output_chunks` have RLS enabled and forced.[^control-api-migrations]
* A row is visible and writable only if `owner_id = current_setting('app.owner_id', true)`.[^control-api-migrations]
* The service sets `app.owner_id` per transaction from the request context. Without it, the
  session sees no rows and no write passes.[^data-model][^control-api-migrations]
* The ingest path (agent-runtime → control-api) carries the run owner from the workflow input and
  sets it the same way.[^data-model]
* The broker tables have no RLS; they are keyed by `run_id`.[^broker-migrations]

### Column-level security

| Table | `<db>_runtime` rights |
| --- | --- |
| `runs` | `SELECT` all; `INSERT` (id, owner_id, prompt, state, created_at); `UPDATE` (state, failure_reason, ended_at, last_seq); no `DELETE` |
| `output_chunks` | `SELECT`, `INSERT` only (append-only) |
| `run_tokens` | `SELECT` without `token_hash`; `INSERT`; `UPDATE` (revoked_at) only; no `DELETE` |
| `credential_use_records` | `INSERT` (run_id, at, upstream_status, outcome) only (append-only audit) |

Sources: data model and migrations.[^data-model][^control-api-migrations][^broker-migrations]

* The token check is the `SECURITY DEFINER` function `consume_run_token(token_hash)`. It checks
  and counts in one conditional `UPDATE` and returns `(outcome, run_id)`, never the hash. Its
  `search_path` is pinned.[^broker-migrations][^research-r10]
* The audit stores no credential value and no request or response body.[^broker-migrations]

### Tests

* A session with owner A sees 0 rows of owner B; a session without `app.owner_id` sees 0 rows.[^data-model]
* Forbidden column updates, and audit updates or deletes, fail.[^data-model]
* The runtime role cannot read `token_hash`.[^data-model]
* The tests are integration tests in each service.[^access-control-tests]

## Consequences

* A bug in a query cannot read or change rows of another owner; the database enforces it.[^control-api-migrations]
* A missing `app.owner_id` fails closed: empty reads, rejected writes.[^control-api-migrations]
* Sign-in can replace the fixed owner without a schema change.[^research-r10]
* Existing databases need a one-time bootstrap step for the new roles and logins, because the
  init script runs only on an empty data directory.[^research-r10]
* One server for all databases is shared infrastructure; separation is by database and role, not
  by server.[^research-r10]

## Open questions

* Retention and deletion of runs, output, and audit records: not decided in the sources.
* Encryption at rest and of Temporal payloads: in the extracted constitution draft only, not in
  force.
* The project owner has not yet approved this ADR.

[^constitution]: Project constitution v3.0.0
[^research-r10]: Research R10: Storage
[^data-model]: Data model: data ownership and access control
[^control-api-migrations]: control-api migrations
[^broker-migrations]: credential-broker migrations
[^access-control-tests]: Access control integration tests
