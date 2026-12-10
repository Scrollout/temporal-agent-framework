---
type: Architecture Section
title: "5. Building Block View"
description: "arc42 section 5: the static decomposition of the system into building blocks and their dependencies."
tags: [arc42, architecture, arc42-section-05]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T01:00:00Z" }
sources:
  - id: arc42-section-5
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/05_building_block_view.adoc
    title: "arc42 template (EN), section 5: Building Block View"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Technical Context, Project Structure, Complexity Tracking)"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md at commit 35623a2 (outside the bundle)"
    title: "Internal contracts: run workflow, ingest API, broker API, sandbox runner, CLI"
  - id: control-api-contract
    resource: "repository file services/control-api/api/v1/main.tsp at commit 35623a2 (outside the bundle)"
    title: "Public API contract of control-api (TypeSpec)"
  - id: data-model
    resource: "repository file specs/001-tracer-bullet/data-model.md at commit 35623a2 (outside the bundle)"
    title: "Data model: Tracer Bullet"
  - id: code
    resource: "repository directories services/, apps/, libs/, tools/ at commit 35623a2 (outside the bundle)"
    title: "Source code as built (module headers)"
  - id: service-yaml
    resource: "repository files services/*/service.yaml at commit 35623a2 (outside the bundle)"
    title: "Service descriptors (purpose, dependencies, budgets)"
---

This section shows the static structure of the framework as built by the tracer bullet
(`001-tracer-bullet`): its building blocks, their source location, and their interfaces.[^arc42-section-5]
Level 1 opens the system of the [Context and Scope](03-context-and-scope.md).
Level 2 opens the three services and the clients. The [Runtime View](06-runtime-view.md) shows
how the blocks cooperate.

## Whitebox Overall System

```mermaid
flowchart LR
  subgraph sys[Temporal Agent Framework]
    ui[UI]
    cli[CLI]
    capi[control-api]
    art[agent-runtime]
    runner[sandbox runner]
    broker[credential-broker]
  end
  temporal[(Temporal)]:::ext
  pg[(PostgreSQL)]:::ext
  k8s[Kubernetes API]:::ext
  model[Model provider]:::ext
  ui -- public API --> capi
  cli -- public API --> capi
  capi -- start, stop signal --> temporal
  temporal -- tasks --> art
  art -- ingest API --> capi
  art -- token API --> broker
  art -- sandbox pod --> k8s
  k8s -. starts .-> runner
  runner -- model proxy --> broker
  broker --> model
  capi --> pg
  broker --> pg
  classDef ext stroke-dasharray: 4 4
```

Dashed boxes are third-party systems; the project does not build them.

**Motivation.** Each service is a vertical slice with one responsibility, its own database, and
a published contract.[^plan] The credential sits in one block only, credential-broker, so no other
block can leak it. Run state that users see sits in control-api; run execution sits in
agent-runtime. Each Rust component is its own Cargo project. There is no root workspace.[^plan]

### Contained Building Blocks

| Building block | Location | Language | Responsibility |
| --- | --- | --- | --- |
| control-api | `services/control-api` | Rust | Public API, run store, run limit, live output (SSE), output ingest, reconciler[^service-yaml] |
| agent-runtime | `services/agent-runtime` | Rust | Temporal worker of `RunWorkflow`; sandbox adapter (one Kata pod per run)[^service-yaml] |
| sandbox runner | `services/agent-runtime/runner` | TypeScript | Calls the model inside the sandbox; writes JSON lines to stdout[^internal-contracts] |
| credential-broker | `services/credential-broker` | Rust | Only holder of the model credential; issues and revokes run tokens; model proxy; audit records[^service-yaml] |
| UI | `apps/ui` | TypeScript (Vite) | Start, list, follow, and stop runs in the browser[^code] |
| CLI | `apps/cli` | Rust | `run`, `list`, `follow`, `stop`, `get`; text or JSON lines[^internal-contracts] |
| telemetry library | `libs/telemetry` | Rust | Configuration loading, tracing and OpenTelemetry export, run span, redaction. Each Rust service uses it by version tag.[^plan][^code] |

Code that does not run in an environment:[^code]

* `tools/e2e/`: end-to-end scripts per user story and the mock model (dev and test only).
* `tools/evals/`: budget measurement and the CI budget gate.
* `tools/checks/`: CI checks, e.g. no SQL text in Rust code.
* `deploy/environments/`: platform deployment per environment (see [Deployment View](07-deployment-view.md)).

### Important Interfaces

| Interface | Owner | Users | Form |
| --- | --- | --- | --- |
| Public API `/v1/runs` | control-api | UI, CLI | HTTP JSON and SSE; TypeSpec → OpenAPI 3[^control-api-contract] |
| Ingest API `/internal/v1/runs/{id}/chunks` and `/state` | control-api | agent-runtime | HTTP JSON, bearer ingest token[^internal-contracts] |
| Run workflow `agent-runtime.RunWorkflow` | agent-runtime | control-api | Temporal workflow on task queue `<prefix>.runs`; signal `stop`; query `state`[^internal-contracts] |
| Token API `/internal/v1/run-tokens` | credential-broker | agent-runtime | HTTP JSON; issue and revoke[^internal-contracts] |
| Model proxy | credential-broker | sandbox runner | HTTP; the run token goes in `x-api-key`[^internal-contracts] |
| Runner process contract | agent-runtime | sandbox runner | Environment in; JSON lines `chunk`, `done`, `error` out[^internal-contracts] |

### Third-party Neighbours

* **Temporal**: runs `RunWorkflow` and its activities. Run state survives a worker failure.[^internal-contracts]
* **PostgreSQL**: databases `control_api` and `credential_broker`, each with a migration role and a runtime role.[^plan]
* **Kubernetes API**: agent-runtime creates and deletes the sandbox pod `run-<runId>` and its token Secret.[^internal-contracts]
* **Model provider**: only credential-broker calls it.[^internal-contracts]
* **OpenTelemetry Collector**: receives logs, metrics, and traces of the services.[^plan]

## Level 2

### White Box control-api

Modules:[^code]

| Module | Responsibility |
| --- | --- |
| `internal/http/` | Public endpoints `start`, `list`, `get`, `output`, `events` (SSE), `stop`; the ingest endpoints; CORS; HTTP metrics |
| `internal/store/` | Run store. Queries are `.sql` files in `queries/`, with bind parameters only |
| `internal/temporal.rs` | Starts `RunWorkflow` (workflow ID `run-<runId>`) and sends `stop` |
| `internal/reconcile.rs` | Starts `RunWorkflow` again for a `running` run without a workflow |
| `migrations/` | The `control_api` schema, with row-level security on `owner_id` |
| `cmd/control-api/main.rs` | Modes `serve` and `migrate` |

* Data: `Run` (states `running`, `completed`, `stopped`, `failed`) and `OutputChunk` (`seq`, `text`).[^data-model]
* Final states never change. No chunk is accepted after a final state.[^data-model]
* control-api holds the state that users see.[^internal-contracts]

### White Box agent-runtime

Modules:[^code]

| Module | Responsibility |
| --- | --- |
| `internal/workflows/run.rs` | `agent-runtime.RunWorkflow`: signal `stop`, query `state` |
| `internal/activities/` | `issueRunToken`, `executeInSandbox`, `deleteSandboxPod`, `revokeRunToken`, `reportState`, and their metrics |
| `internal/sandbox/pod.rs` | Sandbox pod spec: Kata runtime class, non-root, read-only root, no service account token |
| `internal/worker.rs` | The worker and its bounded shutdown (`AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS`) |
| `runner/` | The sandbox runner. Backends `messages_api` and `agent_sdk` (`RUNNER_BACKEND`) |
| `tests/replay/` | Recorded workflow histories; replay tests keep running workflows compatible |

* Each activity is idempotent and keyed by the run ID.[^internal-contracts]
* `executeInSandbox` heartbeats `{ lastSeq, sandboxErrors }`. A retry reattaches to the same pod and continues after `lastSeq`.[^internal-contracts]
* Only the workflow deletes the pod, through `deleteSandboxPod`.[^internal-contracts]

### White Box credential-broker

Modules:[^code]

| Module | Responsibility |
| --- | --- |
| `internal/tokens/` | Issues run tokens (`rtk_…`) and revokes them. Stores only the SHA-256 hash |
| `internal/proxy/` | Checks the run token, replaces it with the real credential, streams the request and the answer, writes a `CredentialUseRecord` |
| `migrations/`, `queries/` | The `credential_broker` schema and its queries |
| `tests/security/` | The credential probe: proves that sandbox code cannot read the credential |

The sandbox never gets the credential. A rejected run token (missing, unknown, expired, revoked, or at its request limit) gets `403` `permission_error` with a fixed body and no credential data; an upstream `401` or `403` passes through unchanged (task T202).[^internal-contracts]

### White Box Clients

* UI (`apps/ui/src/`): `views/` with `start`, `list` (with an open-by-ID field), and `run` (live text, state, Stop); `api/gen/` is the client generated from the OpenAPI contract.[^code]
* CLI (`apps/cli/src/`): `main.rs` (commands and exit codes), `sse.rs` (event stream with `Last-Event-ID` resume), `gen/` (the client generated by progenitor).[^code]
* Exit codes of the CLI: `0` completed, `2` stopped, `3` failed, `1` usage, configuration, API, or connection error.[^internal-contracts]

[^arc42-section-5]: arc42 template (EN), section 5: Building Block View
[^plan]: Implementation plan: Tracer Bullet (Technical Context, Project Structure, Complexity Tracking)
[^internal-contracts]: Internal contracts: run workflow, ingest API, broker API, sandbox runner, CLI
[^control-api-contract]: Public API contract of control-api (TypeSpec)
[^data-model]: Data model: Tracer Bullet
[^code]: Source code as built (module headers)
[^service-yaml]: Service descriptors (purpose, dependencies, budgets)
