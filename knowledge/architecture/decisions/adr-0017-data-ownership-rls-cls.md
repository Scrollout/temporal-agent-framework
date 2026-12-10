---
type: Architecture Decision
title: "ADR-0017: Data ownership, row-level security, and column-level security"
description: "Each service owns its own PostgreSQL database; inside it a migrator role owns the schema, a least-privilege runtime role uses it, row-level security on owner_id scopes runs and output per owner, and column-level grants limit writes, make audit append-only, and hide token hashes."
tags: [adr, data, postgresql, security, rls, cls, ownership]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/.specify/memory/constitution.md?plain=1#L99-L104"
    title: "Constitution v3.0.0 principle IX: slices share no private code, data stores, or queues"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: research-r10
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/specs/001-tracer-bullet/research.md?plain=1#L215-L249"
    title: "research.md R10 Storage: database per service, roles and logins, fixed owner until sign-in"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: data-model
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/specs/001-tracer-bullet/data-model.md?plain=1#L79-L116"
    title: "data-model.md, Data ownership and access control: roles, RLS, CLS, tests"
    last_modified: "2026-12-09T01:10:15+02:00"
  - id: control-api-migrations
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/services/control-api/migrations
    title: "control-api migrations 0001_roles, 0002_runs, 0003_output_chunks: roles, RLS on owner_id, grants"
    last_modified: "2026-12-09T00:04:46+02:00"
  - id: broker-migrations
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/services/credential-broker/migrations
    title: "credential-broker migrations 0001_roles, 0002_run_tokens, 0003_credential_use_records: grants, consume_run_token"
    last_modified: "2026-12-09T01:01:53+02:00"
  - id: access-control-tests
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/services
    title: "access_control.rs integration tests of control-api and credential-broker"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-09: ADR-0017 added as draft (proposed)"
---

# Data ownership, row-level security, and column-level security

Each service owns its own PostgreSQL database. Inside each database, a migrator role owns the
schema and a least-privilege runtime role uses it. Row-level security (RLS) on `owner_id` scopes
runs and output per owner. Column-level grants (CLS) limit writes, make the audit append-only,
and hide token hashes.

**Status:** proposed · **Date:** 2026-12-09 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Slices must not share private code, data stores, or execution queues
([ADR-0006](adr-0006-modular-vertical-slices.md)).[^constitution] All services use PostgreSQL
([ADR-0011](adr-0011-postgresql-and-pinned-versions.md)). There is no sign-in yet; until it
exists, one fixed owner comes from configuration.[^research-r10] Adding ownership after sign-in
would change the schema and every query, so it is built now.[^research-r10]

## Considered Options

* One database per service, with RLS on `owner_id` and column-level grants

## Decision Outcome

Chosen option: "One database per service, with RLS on `owner_id` and column-level grants", because
slices must not share data stores, and adding ownership after sign-in would change the schema and
every query.[^constitution][^research-r10]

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

### Consequences

* Good, because a bug in a query cannot read or change rows of another owner; the database
  enforces it.[^control-api-migrations]
* Good, because a missing `app.owner_id` fails closed: empty reads, rejected
  writes.[^control-api-migrations]
* Good, because sign-in can replace the fixed owner without a schema change.[^research-r10]
* Bad, because existing databases need a one-time bootstrap step for the new roles and logins,
  because the init script runs only on an empty data directory.[^research-r10]
* Neutral, because one server for all databases is shared infrastructure; separation is by
  database and role, not by server.[^research-r10]

### Confirmation

* A session with owner A sees 0 rows of owner B; a session without `app.owner_id` sees 0 rows.[^data-model]
* Forbidden column updates, and audit updates or deletes, fail.[^data-model]
* The runtime role cannot read `token_hash`.[^data-model]
* The tests are integration tests in each service.[^access-control-tests]

## More Information

### Open questions

* Retention and deletion of runs, output, and audit records: not decided in the sources.
* Encryption at rest and of Temporal payloads: in the extracted constitution draft only, not in
  force.

[^constitution]: Constitution v3.0.0 principle IX: slices share no private code, data stores, or queues
[^research-r10]: research.md R10 Storage: database per service, roles and logins, fixed owner until sign-in
[^data-model]: data-model.md, Data ownership and access control: roles, RLS, CLS, tests
[^control-api-migrations]: control-api migrations 0001_roles, 0002_runs, 0003_output_chunks: roles, RLS on owner_id, grants
[^broker-migrations]: credential-broker migrations 0001_roles, 0002_run_tokens, 0003_credential_use_records: grants, consume_run_token
[^access-control-tests]: access_control.rs integration tests of control-api and credential-broker
[^adr-log]: Bundle log 2026-12-09: ADR-0017 added as draft (proposed)
