---
type: Architecture Section
title: "8. Cross-cutting Concepts"
description: "arc42 section 8: practices, patterns, regulations, and solution ideas that apply across multiple building blocks."
tags: [arc42, architecture, arc42-section-08]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: arc42-section-8
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/08_concepts.adoc
    title: "arc42 template (EN), section 8: Cross-cutting Concepts"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
  - id: adr-0016
    resource: /architecture/decisions/adr-0016-verus-formal-verification.md
    title: "ADR-0016: Verus for formal verification of security-critical Rust logic"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: Data ownership, row-level security, and column-level security"
  - id: adr-0018
    resource: /architecture/decisions/adr-0018-components-and-telemetry-scope.md
    title: "ADR-0018: Components and the scope of telemetry"
  - id: broker-code
    resource: "repository files services/credential-broker/internal/{tokens,proxy}/mod.rs at commit 35623a2 (outside the bundle)"
    title: "credential-broker token and proxy module headers"
  - id: broker-overlays
    resource: "repository files services/credential-broker/deploy/overlays/{dev,test,prod}/kustomization.yaml at commit 35623a2 (outside the bundle)"
    title: "credential-broker overlays (token TTL, request limit)"
  - id: probe
    resource: "repository file services/credential-broker/tests/security/credential_probe.rs at commit 35623a2 (outside the bundle)"
    title: "Credential probe test"
  - id: workflow-code
    resource: "repository file services/agent-runtime/internal/workflows/run.rs at commit 35623a2 (outside the bundle)"
    title: "RunWorkflow: retry policy, patch markers, failure reasons"
  - id: replay
    resource: "repository directory services/agent-runtime/tests/replay/ at commit 35623a2 (outside the bundle)"
    title: "Workflow replay tests and recorded histories"
  - id: sandbox-pod
    resource: "repository files services/agent-runtime/internal/sandbox/pod.rs and services/agent-runtime/deploy/base/rbac.yaml at commit 35623a2 (outside the bundle)"
    title: "Sandbox pod spec and agent-runtime RBAC"
  - id: network-policies
    resource: "repository file deploy/environments/base/network/network-policies.yaml at commit 35623a2 (outside the bundle)"
    title: "Base network policies"
  - id: no-sql-check
    resource: "repository file tools/checks/no-sql-in-code.sh at commit 35623a2 (outside the bundle)"
    title: "CI check: no SQL text in Rust code"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Technical Context, Constitution Check)"
  - id: telemetry-lib
    resource: "repository file libs/telemetry/src/lib.rs at commit 35623a2 (outside the bundle)"
    title: "Telemetry library module header"
  - id: cli-client
    resource: "repository files apps/cli/src/client.rs and apps/ui/scripts/gen-api.ts at commit 35623a2 (outside the bundle)"
    title: "Generated API clients of the CLI and the UI"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md at commit 35623a2 (outside the bundle)"
    title: "Internal contracts (CLI exit codes)"
---

This section describes the rules and patterns that apply to more than one building block of the
framework.[^arc42-section-8]
Each concept states the rule and how the code as built applies it.

## Credential Handling

Agents, their tools, and their sandboxes cannot read the credential in any form. The credential
does not appear in prompts, tool results, logs, traces, or execution history. Each use is scoped,
limited, revocable, and audited.[^constitution-v3-0-1]

As built:

* Only credential-broker reads the credential. It comes from a Kubernetes Secret.[^broker-code]
* A sandbox gets a run token (`rtk_` + 256 random bits). The broker stores only its SHA-256 hash.[^broker-code]
* A token expires after `BROKER_TOKEN_TTL_SECONDS` and allows `BROKER_REQUEST_LIMIT` requests (initial values 3600 s and 200).[^broker-overlays]
* The proxy checks and counts the token in one atomic database step. Then it replaces the token with the credential.[^broker-code]
* Error bodies are fixed text. Headers are never logged. Redirects are not followed.[^broker-code]
* Each proxied request writes one `CredentialUseRecord` with the run ID and the outcome, never the credential.[^broker-code]
* The credential probe test sets a canary as the broker credential. The runner hunts for it in probe mode. Any hit of the canary in an output channel fails the test. It runs locally in CI and in a cluster.[^probe]

## Durability and Workflow Versioning

* Each activity is idempotent and keyed by the run ID. A retried `issueRunToken` revokes the old token and issues a new one.[^broker-code]
* A change to workflow logic uses a patch marker, e.g. `delete-sandbox-pod`, `worker-loss-budget`, `execute-time-bound`. Running workflows keep their old path.[^workflow-code]
* Replay tests run recorded histories against the current workflow code.[^replay]

## Isolation and Least Privilege

* Each sandbox pod runs with the Kata runtime class, as non-root, with a read-only root file system, and without a service account token.[^sandbox-pod]
* The runner image is pinned by digest.[^sandbox-pod]
* agent-runtime may only create, get, and delete pods, read pod logs, and create and delete Secrets in `agents-sandbox`.[^sandbox-pod]
* Each namespace denies all traffic by default. A sandbox reaches only credential-broker and CoreDNS.[^network-policies]

## Data Ownership and Access Control

* Each service owns its own database; no service has a role in another service's database.[^adr-0017]
* A migrator role owns the schema; the service uses a least-privilege runtime role that cannot bypass RLS.[^adr-0017]
* Row-level security on `owner_id` scopes runs and output per owner. Without `app.owner_id`, a session sees no rows.[^adr-0017]
* Column-level grants limit updates, make output and audit append-only, and hide token hashes.[^adr-0017]

Detail: [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md).

## Persistence and Queries

* Each query is one `.sql` file under `queries/`, loaded at compile time with `sqlx::query_file!`. Queries use bind parameters only.[^plan]
* A CI check rejects SQL text in Rust code.[^no-sql-check]

## Configuration

Secrets, environment-specific values, names, data, and queries are not hardcoded. Code does not
branch on an environment name. One build artifact runs in each environment.[^constitution-v3-0-1]
All values come from environment variables; the Kustomize overlays set them.[^plan] Values
marked `INITIAL` in the overlays wait for eval results.[^broker-overlays]

## API Contracts and Generated Clients

* The public API is TypeSpec, compiled to OpenAPI 3.[^plan]
* The CLI client is generated by progenitor; the UI client is generated from the same OpenAPI file. CI fails if a committed client differs from the contract.[^cli-client]

## Error Handling

* A run failure is a workflow result (`failed`), not a workflow failure.[^workflow-code]
* A failure reason is readable and at most 500 characters. Words that hold `rtk_` or `sk-ant-` become `[redacted]`.[^workflow-code]
* The CLI maps the final state to its exit code: `0` completed, `2` stopped, `3` failed.[^internal-contracts]

## Observability

Each component emits structured logs, metrics, and traces, correlated across agents. Telemetry
contains no secrets.[^constitution-v3-0-1] A component is a deployable framework service or the
sandbox runner; the UI and the CLI are not components.[^constitution-v3-0-1] The sandbox runner
exports no telemetry itself: agent-runtime emits its events as logs, metrics, and spans of the run.[^adr-0018]

* `libs/telemetry` exports all three signals over OTLP/HTTP and redacts logs, spans, log records, and metric attributes before export. `run_span` correlates each log line and span with a run ID.[^telemetry-lib]
* One OpenTelemetry Collector in namespace `platform` receives them and prints them with a debug exporter. There is no telemetry backend and no retention yet.[^adr-0013]
* Metric attributes are bounded and hold no run ID; traces and logs carry the correlation to the run.[^adr-0013]

Detail: [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md).

## Testing

Tests are written before the implementation and fail first. Tests do not depend on live model
calls by default.[^constitution-v3-0-1]

| Level | Location | Model |
| --- | --- | --- |
| Unit and contract tests | `tests/contract/` of control-api and credential-broker; `apps/*/tests/` | None |
| Integration tests with PostgreSQL | `tests/integration/` (`tools/with-postgres.sh`) | None |
| Workflow replay tests | `services/agent-runtime/tests/replay/` | None |
| End-to-end scripts per user story | `tools/e2e/us*.sh` | Mock model |
| UI browser tests (Playwright) | `apps/ui/tests/e2e/` | Mock model |

Sources: the plan[^plan] and the replay tests.[^replay]

## Formal Verification (decided, not built)

* Draft decision: verify pure, synchronous Rust functions on a security boundary with Verus, e.g. run-token format, `run_id` validation, and log redaction.[^adr-0016]
* Async, I/O, and framework code is not verified; tests cover it.[^adr-0016]
* No crate has Verus configuration yet, and CI runs no Verus step (commit 35623a2).

Detail: [ADR-0016](decisions/adr-0016-verus-formal-verification.md).

[^arc42-section-8]: arc42 template (EN), section 8: Cross-cutting Concepts
[^constitution-v3-0-1]: Project constitution v3.0.1
[^adr-0013]: ADR-0013: Telemetry export and OpenTelemetry Collector
[^adr-0016]: ADR-0016: Verus for formal verification of security-critical Rust logic
[^adr-0017]: ADR-0017: Data ownership, row-level security, and column-level security
[^adr-0018]: ADR-0018: Components and the scope of telemetry
[^broker-code]: credential-broker token and proxy module headers
[^broker-overlays]: credential-broker overlays (token TTL, request limit)
[^probe]: Credential probe test
[^workflow-code]: RunWorkflow: retry policy, patch markers, failure reasons
[^replay]: Workflow replay tests and recorded histories
[^sandbox-pod]: Sandbox pod spec and agent-runtime RBAC
[^network-policies]: Base network policies
[^no-sql-check]: CI check: no SQL text in Rust code
[^plan]: Implementation plan: Tracer Bullet (Technical Context, Constitution Check)
[^telemetry-lib]: Telemetry library module header
[^cli-client]: Generated API clients of the CLI and the UI
[^internal-contracts]: Internal contracts (CLI exit codes)
