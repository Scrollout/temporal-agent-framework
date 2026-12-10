---
type: Architecture Section
title: "5. Building Block View"
description: "arc42 section 5: the static decomposition of the system into building blocks and their dependencies."
tags: [arc42, architecture, arc42-section-05]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T12:00:00Z" }
sources:
  - id: arc42-section-5
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/05_building_block_view.adoc
    title: "arc42 template (EN), section 5: Building Block View"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 270c207 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Technical Context, Project Structure)"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md at commit 270c207 (outside the bundle)"
    title: "Internal contracts: run workflow, ingest API, broker API, sandbox runner, CLI"
  - id: control-api-contract
    resource: "repository file services/control-api/api/v1/main.tsp at commit 270c207 (outside the bundle)"
    title: "Public API contract of control-api (TypeSpec)"
  - id: data-model
    resource: "repository file specs/001-tracer-bullet/data-model.md at commit 270c207 (outside the bundle)"
    title: "Data model: Tracer Bullet"
  - id: code
    resource: "repository directories services/, apps/, libs/telemetry/ at commit 270c207 (outside the bundle)"
    title: "Source code as built (module headers)"
---

The building block view shows the static decomposition of the system into building blocks (modules, components, subsystems, classes, interfaces, packages, libraries, frameworks, layers, and so on) and their dependencies. This view is mandatory for every architecture documentation; in analogy to a house, it is the floor plan.[^arc42-section-5]

This view describes the system as built by the tracer bullet feature (`001-tracer-bullet`).
It covers one run path: start, stream, stop, list, and survive a worker restart.
The scenarios that use these blocks are in the [Runtime View](06-runtime-view.md).

## Whitebox Overall System

The system has three services, one sandbox runner, two clients, and one technical library.[^plan]
Each Rust component is its own Cargo project. There is no root workspace.[^plan]
The services share no private code. Each service owns its database and publishes its contract.[^plan]

| Building block | Language | Responsibility | Interfaces |
| --- | --- | --- | --- |
| control-api (`services/control-api`) | Rust | Public API, run store, run limit, live output (SSE), output ingest, reconciler | Public API `/v1/runs` (TypeSpec → OpenAPI); ingest API `/internal/v1/runs/{id}/…` |
| agent-runtime (`services/agent-runtime`) | Rust | Temporal worker of `RunWorkflow`, sandbox adapter (one Kata pod per run), runner image | Workflow contract (task queue `<prefix>.runs`); runner process contract |
| sandbox runner (`services/agent-runtime/runner`) | TypeScript | Calls the model in the sandbox, writes JSON lines to stdout | Environment in, JSON lines out |
| credential-broker (`services/credential-broker`) | Rust | Holds the model credential, issues and revokes run tokens, model proxy, audit records | Token API `/internal/v1/run-tokens`; model proxy |
| UI (`apps/ui`) | TypeScript (Vite) | Start, list, follow, and stop runs in the browser | Generated client of the public API |
| CLI (`apps/cli`) | Rust | `run`, `list`, `follow`, `stop`, `get`; text or JSON lines | Generated client of the public API |
| telemetry library (`libs/telemetry`) | Rust | Tracing and OpenTelemetry setup, run span, redaction, configuration loading | Consumed by each Rust service by version tag |

Sources: the plan[^plan], the contracts[^internal-contracts], and the public API[^control-api-contract].

External dependencies:

- **Temporal**: runs `RunWorkflow` and its activities. Run state survives a worker failure.[^internal-contracts]
- **PostgreSQL**: databases `control_api` and `credential_broker`, each with a migration role and a runtime role.[^plan]
- **Kubernetes API**: agent-runtime creates and deletes the sandbox pod `run-<runId>` and its token Secret.[^internal-contracts]
- **Model API**: only credential-broker calls it. The sandbox reaches it only through the broker.[^internal-contracts]
- **OpenTelemetry Collector**: receives logs, metrics, and traces of the services.[^plan]

Dependencies between the blocks:

- UI and CLI → control-api (public API only).
- control-api → Temporal (start `RunWorkflow`, send the `stop` signal).
- agent-runtime → credential-broker (token API), control-api (ingest API), Kubernetes API.
- sandbox runner → credential-broker (model proxy, with the run token as `x-api-key`).
- credential-broker → model API (with the real credential).

## Level 2

### control-api

Modules, from the source code:[^code]

- `internal/http/`: the public endpoints `start`, `list`, `get`, `output`, `events` (SSE), `stop`, the ingest endpoints, CORS, and HTTP metrics.
- `internal/store/`: the run store. Queries are `.sql` files in `queries/`, with bind parameters only.
- `internal/temporal.rs`: starts `RunWorkflow` (workflow ID `run-<runId>`) and sends `stop`.
- `internal/reconcile.rs`: starts `RunWorkflow` again for a `running` run without a workflow.
- `migrations/`: the `control_api` schema with row-level security on `owner_id`.

Data: `Run` (states `running`, `completed`, `stopped`, `failed`) and `OutputChunk` (`seq`, `text`).[^data-model]
Final states never change. No chunk is accepted after a final state.[^data-model]
control-api holds the state that users see.[^internal-contracts]

### agent-runtime

Modules, from the source code:[^code]

- `internal/workflows/run.rs`: `agent-runtime.RunWorkflow`. Signal `stop`, query `state`.
- `internal/activities/`: `issueRunToken`, `executeInSandbox`, `deleteSandboxPod`, `revokeRunToken`, `reportState`, and their metrics.
- `internal/sandbox/pod.rs`: builds the sandbox pod spec (Kata runtime class, non-root, read-only root, no service account token).
- `internal/worker.rs`: the worker and its bounded shutdown (`AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS`).
- `runner/`: the sandbox runner. Backends `messages_api` and `agent_sdk` (`RUNNER_BACKEND`).

Each activity is idempotent and keyed by the run ID.[^internal-contracts]
`executeInSandbox` heartbeats `{ lastSeq, sandboxErrors }`. A retry reattaches to the same pod and continues after `lastSeq`.[^internal-contracts]
Only the workflow deletes the pod, through `deleteSandboxPod`.[^internal-contracts]

### credential-broker

Modules, from the source code:[^code]

- `internal/tokens/`: issues run tokens (`rtk_…`) and revokes them.
- `internal/proxy/`: checks the run token, replaces it with the real credential, forwards the request, and writes a `CredentialUseRecord`.
- `migrations/` and `queries/`: the `credential_broker` schema and its queries.

The sandbox never gets the credential. An invalid run token gets `401` with no credential data.[^internal-contracts]

### Clients

- UI views (`apps/ui/src/views/`): `start`, `list` (with an open-by-ID field), `run` (live text, state, Stop).[^code]
- CLI (`apps/cli/src/`): `main.rs` (commands and exit codes), `sse.rs` (event stream with `Last-Event-ID` resume), `gen/` (the generated client).[^code]
- Exit codes of the CLI: `0` completed, `2` stopped, `3` failed, `1` usage, configuration, API, or connection error.[^internal-contracts]

[^arc42-section-5]: arc42 template (EN), section 5: Building Block View
[^plan]: Implementation plan: Tracer Bullet (Technical Context, Project Structure)
[^internal-contracts]: Internal contracts: run workflow, ingest API, broker API, sandbox runner, CLI
[^control-api-contract]: Public API contract of control-api (TypeSpec)
[^data-model]: Data model: Tracer Bullet
[^code]: Source code as built (module headers)
