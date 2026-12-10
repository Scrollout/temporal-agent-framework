---
type: Architecture Section
title: "5. Building Block View"
description: "arc42 section 5: the static decomposition of the system into building blocks and their dependencies."
tags: [arc42, architecture, arc42-section-05]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T00:30:00Z" }
sources:
  - id: plan
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/plan.md
    title: "plan.md Technical Context, Project Structure: slices, no root workspace, databases, collector"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: internal-contracts
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/9c592dd522aae9a2a2736c008a22fb1fe42eb608/specs/001-tracer-bullet/contracts/internal-contracts.md
    title: "internal-contracts.md (T202): RunWorkflow, ingest, token API, model proxy 403, runner, CLI exit codes"
    last_modified: "2026-12-10T19:34:32+02:00"
  - id: control-api-contract
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/control-api/api/v1/main.tsp#L60-L143"
    title: "control-api main.tsp /v1/runs: public API of the UI and the CLI"
    last_modified: "2026-12-10T01:45:43+02:00"
  - id: data-model
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/data-model.md?plain=1#L5-L38"
    title: "data-model.md Run and OutputChunk: states, seq, final states"
    last_modified: "2026-12-09T01:10:15+02:00"
  - id: code
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894
    title: "Source at 35623a2 (services/, apps/, libs/, tools/): module headers, UI views, CLI files"
  - id: control-api-internal
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/642b817a150c48c3475000884631ff1e8fd4d009/services/control-api/internal"
    title: "control-api internal/: http (public API; run limit in http/runs.rs), store, reconcile.rs"
  - id: service-yaml
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services
    title: "services/*/service.yaml purpose: role of control-api, agent-runtime, credential-broker"
    last_modified: "2026-12-10T10:17:14+02:00"
  - id: network-policies
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1b3c9d599ba98b8aadc6bb06147264a59d74d67b/deploy/environments/base/network/network-policies.yaml
    title: "network-policies.yaml (T188, T190): ports 7233, 8080, 8081, 5432, 6443, 4318"
    last_modified: "2026-12-10T17:14:44+02:00"
  - id: c4-notation
    resource: https://c4model.com/diagrams/notation
    title: "C4 model: Notation (element type, technology, legend)"
---

This section shows the static structure of the framework as built by the tracer bullet
(`001-tracer-bullet`): its building blocks, their source location, and their interfaces.
Level 1 opens the system of the [Context and Scope](03-context-and-scope.md).
Level 2 opens the three services and the clients. The [Runtime View](06-runtime-view.md) shows
how the blocks cooperate.

## Whitebox Overall System

C4 Container diagram, in C4 notation: each element shows its type and technology, and each diagram has a legend.[^c4-notation]

```mermaid
flowchart LR
  user["<b>User</b><br/>[Person]<br/>Starts, follows, lists,<br/>and stops runs"]:::person
  operator["<b>Operator</b><br/>[Person]<br/>Delegates the credential;<br/>reads telemetry"]:::person
  model["<b>Model provider</b><br/>[Software System, external: Claude API]<br/>Answers model requests"]:::external

  subgraph sys["Temporal Agent Framework [Software System]"]
    ui["<b>UI</b><br/>[Container: TypeScript, Vite, nginx]<br/>Start, list, follow, and<br/>stop runs in the browser"]:::container
    cli["<b>CLI</b><br/>[Container: Rust binary]<br/>run, list, follow, stop, get;<br/>text or JSON lines"]:::container
    capi["<b>control-api</b><br/>[Container: Rust, axum]<br/>Public API, run store, run limit,<br/>live output, ingest, reconciler"]:::container
    art["<b>agent-runtime</b><br/>[Container: Rust, Temporal worker]<br/>Runs RunWorkflow; one<br/>Kata sandbox pod per run"]:::container
    runner["<b>sandbox runner</b><br/>[Container: TypeScript, Node 24]<br/>Calls the model in the sandbox;<br/>writes JSON lines to stdout"]:::container
    broker["<b>credential-broker</b><br/>[Container: Rust, axum]<br/>Only holder of the credential;<br/>run tokens, model proxy, audit"]:::container
    pg[("<b>PostgreSQL</b><br/>[Container: Database, PostgreSQL, third-party]<br/>Databases control_api, credential_broker,<br/>temporal, temporal_visibility")]:::thirdparty
    temporal["<b>Temporal</b><br/>[Container: Temporal Server, third-party]<br/>Runs RunWorkflow durably;<br/>task queue &lt;prefix&gt;.runs"]:::thirdparty
    k8s["<b>Kubernetes API</b><br/>[Container: k3s with Kata, third-party]<br/>Runs the sandbox pods"]:::thirdparty
    otel["<b>OpenTelemetry Collector</b><br/>[Container: third-party]<br/>Receives logs, metrics, traces;<br/>debug exporter"]:::thirdparty
  end

  user -- "Starts, follows, stops runs<br/>[web browser, HTTP]" --> ui
  user -- "Runs run, list, follow, stop, get<br/>[terminal]" --> cli
  ui -- "Calls the public API /v1<br/>[HTTP JSON, SSE]" --> capi
  cli -- "Calls the public API /v1<br/>[HTTP JSON, SSE]" --> capi
  capi -- "Starts RunWorkflow, signals stop<br/>[Temporal client, gRPC 7233]" --> temporal
  art -- "Polls workflow and activity tasks<br/>[Temporal worker, gRPC 7233]" --> temporal
  art -- "Forwards chunks and final state<br/>[ingest API /internal/v1, HTTP JSON, 8081]" --> capi
  art -- "Issues and revokes run tokens<br/>[token API, HTTP JSON, 8081]" --> broker
  art -- "Creates and deletes the pod and its token<br/>Secret; follows the pod log [HTTPS 6443]" --> k8s
  k8s -. "Starts in a Kata pod run-&lt;runId&gt;" .-> runner
  runner -- "Sends model requests with the run token<br/>[model proxy, HTTP, x-api-key, 8080]" --> broker
  broker -- "Forwards requests with the credential<br/>[HTTPS 443]" --> model
  capi -- "Reads and writes runs and chunks;<br/>LISTEN/NOTIFY [SQL, TCP 5432]" --> pg
  broker -- "Stores token hashes and audit records<br/>[SQL, TCP 5432]" --> pg
  temporal -- "Persists history and visibility<br/>[SQL, TCP 5432]" --> pg
  capi & art & broker -- "Export telemetry<br/>[OTLP/HTTP, 4318]" --> otel
  operator -- "Creates the credential Secret<br/>[kubectl scripts]" --> k8s
  operator -. "Reads telemetry<br/>[debug exporter output, via the platform]" .-> otel

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style sys fill:none,stroke:#1168bd,stroke-dasharray:6 3
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lp["Person"]:::person
    lc["Container built by the project"]:::container
    lt["Third-party container:<br/>deployed, not built"]:::thirdparty
    le["External software system"]:::external
    la["A"] -- "Request or call [technology]" --> lb["B"]
    lx["A"] -. "Indirect: via the platform" .-> ly["B"]
    lp ~~~ lc ~~~ lt ~~~ le ~~~ la ~~~ lx
  end
  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  classDef plain fill:none,stroke:#888888
  class la,lb,lx,ly plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

Third-party containers (dashed border) run inside the system boundary: the project deploys them in
each environment but does not build them. So the [Context and Scope](03-context-and-scope.md)
does not show them. The ports on the arrows come from the base network policies.[^network-policies]

**Motivation.** Each service is a vertical slice with one responsibility, its own database, and
a published contract.[^plan] The credential sits in one block only, credential-broker, so no other
block can leak it. Run state that users see sits in control-api; run execution sits in
agent-runtime. Each Rust component is its own Cargo project. There is no root workspace.[^plan]

### Contained Building Blocks

| Building block | Location | Language | Responsibility |
| --- | --- | --- | --- |
| control-api | `services/control-api` | Rust | Public API, run store, run limit, live output (SSE), output ingest, reconciler[^service-yaml][^control-api-internal] |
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

C4 Component diagram of control-api.

```mermaid
flowchart LR
  ui["<b>UI</b><br/>[Container: TypeScript]"]:::container
  cli["<b>CLI</b><br/>[Container: Rust]"]:::container
  art["<b>agent-runtime</b><br/>[Container: Rust]"]:::container
  temporal["<b>Temporal</b><br/>[Container: third-party]"]:::thirdparty
  pg[("<b>PostgreSQL</b><br/>[Container: Database, third-party]<br/>database control_api")]:::thirdparty

  subgraph capi["control-api [Container: Rust, axum]"]
    pub["<b>Public API</b><br/>[Component: axum router, internal/http/]<br/>start, list, get, output, events (SSE),<br/>stop; CORS; HTTP metrics; port 8080"]:::component
    ing["<b>Ingest API</b><br/>[Component: axum router, internal/http/ingest.rs]<br/>Accepts chunks and final state;<br/>bearer ingest token; port 8081"]:::component
    store["<b>Run store</b><br/>[Component: sqlx, internal/store/]<br/>Runs and chunks with row-level security;<br/>.sql queries; one shared LISTEN connection"]:::component
    starter["<b>Workflow starter</b><br/>[Component: Temporal client, internal/temporal.rs]<br/>Starts RunWorkflow run-&lt;runId&gt;;<br/>signals stop; describes a workflow"]:::component
    rec["<b>Reconciler</b><br/>[Component: Rust task, internal/reconcile.rs]<br/>Starts RunWorkflow again for a<br/>running run without a workflow"]:::component
  end

  ui -- "Calls /v1<br/>[HTTP JSON, SSE]" --> pub
  cli -- "Calls /v1<br/>[HTTP JSON, SSE]" --> pub
  art -- "Posts chunks and state<br/>[HTTP JSON, /internal/v1]" --> ing
  pub -- "Stores and reads runs;<br/>waits for NOTIFY" --> store
  pub -- "Starts a run, sends stop" --> starter
  ing -- "Stores chunks and final state" --> store
  rec -- "Lists running runs;<br/>stores a final state" --> store
  rec -- "Starts again or describes" --> starter
  starter -- "Starts, signals, describes<br/>[gRPC 7233]" --> temporal
  store -- "Reads and writes<br/>[SQL, TCP 5432]" --> pg

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style capi fill:none,stroke:#438dd5,stroke-dasharray:6 3
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lk["Component in this container"]:::component
    lc["Other container of the system"]:::container
    lt["Third-party container:<br/>deployed, not built"]:::thirdparty
    la["A"] -- "Call [technology]" --> lb["B"]
    lk ~~~ lc ~~~ lt ~~~ la
  end
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef plain fill:none,stroke:#888888
  class la,lb plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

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

C4 Component diagram of agent-runtime.

```mermaid
flowchart LR
  temporal["<b>Temporal</b><br/>[Container: third-party]"]:::thirdparty
  capi["<b>control-api</b><br/>[Container: Rust]<br/>ingest API"]:::container
  broker["<b>credential-broker</b><br/>[Container: Rust]<br/>token API"]:::container
  k8s["<b>Kubernetes API</b><br/>[Container: k3s with Kata, third-party]"]:::thirdparty
  runner["<b>sandbox runner</b><br/>[Container: TypeScript]"]:::container

  subgraph art["agent-runtime [Container: Rust, Temporal worker]"]
    worker["<b>Worker</b><br/>[Component: Temporal SDK, internal/worker.rs]<br/>Polls the task queue; bounded<br/>shutdown grace period"]:::component
    wf["<b>RunWorkflow</b><br/>[Component: Temporal workflow, internal/workflows/run.rs]<br/>Orders the activities;<br/>signal stop, query state"]:::component
    tok["<b>Token activities</b><br/>[Component: activities/token.rs]<br/>issueRunToken, revokeRunToken;<br/>per-run token Secret"]:::component
    sbx["<b>Sandbox activities</b><br/>[Component: activities/sandbox.rs]<br/>executeInSandbox, deleteSandboxPod,<br/>reportState; heartbeat lastSeq"]:::component
    pod["<b>Pod spec builder</b><br/>[Component: sandbox/pod.rs]<br/>Kata runtime class, non-root,<br/>read-only root; no cluster access"]:::component
  end

  worker -- "Polls tasks<br/>[gRPC 7233]" --> temporal
  worker -- "Runs" --> wf
  worker -- "Runs" --> tok
  worker -- "Runs" --> sbx
  wf -. "Schedules, via Temporal" .-> tok
  wf -. "Schedules, via Temporal" .-> sbx
  tok -- "Issues and revokes run tokens<br/>[HTTP JSON, 8081]" --> broker
  tok -- "Creates and deletes the token Secret<br/>[HTTPS 6443]" --> k8s
  sbx -- "Builds the pod spec" --> pod
  sbx -- "Creates and deletes the pod;<br/>follows its log [HTTPS 6443]" --> k8s
  sbx -- "Posts chunks and final state<br/>[HTTP JSON, 8081]" --> capi
  k8s -. "Starts in a Kata pod" .-> runner

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style art fill:none,stroke:#438dd5,stroke-dasharray:6 3
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lk["Component in this container"]:::component
    lc["Other container of the system"]:::container
    lt["Third-party container:<br/>deployed, not built"]:::thirdparty
    la["A"] -- "Call [technology]" --> lb["B"]
    lx["A"] -. "Indirect: via Temporal or Kubernetes" .-> ly["B"]
    lk ~~~ lc ~~~ lt ~~~ la ~~~ lx
  end
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef plain fill:none,stroke:#888888
  class la,lb,lx,ly plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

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

C4 Component diagram of credential-broker.

```mermaid
flowchart LR
  art["<b>agent-runtime</b><br/>[Container: Rust]"]:::container
  runner["<b>sandbox runner</b><br/>[Container: TypeScript]"]:::container
  pg[("<b>PostgreSQL</b><br/>[Container: Database, third-party]<br/>database credential_broker")]:::thirdparty
  model["<b>Model provider</b><br/>[Software System, external]<br/>mock model in dev and test"]:::external

  subgraph broker["credential-broker [Container: Rust, axum]"]
    tok["<b>Token API</b><br/>[Component: axum router, internal/tokens/]<br/>Issues rtk_ run tokens and revokes them;<br/>stores only the SHA-256 hash; port 8081"]:::component
    proxy["<b>Model proxy</b><br/>[Component: axum router, internal/proxy/]<br/>Checks the run token, inserts the credential,<br/>streams; writes CredentialUseRecord; port 8080"]:::component
  end

  art -- "Issues and revokes run tokens<br/>[HTTP JSON, /internal/v1/run-tokens]" --> tok
  runner -- "Sends model requests<br/>[HTTP, run token in x-api-key]" --> proxy
  tok -- "Stores token hashes<br/>[SQL, TCP 5432]" --> pg
  proxy -- "Checks and consumes the run token;<br/>writes audit records [SQL, TCP 5432]" --> pg
  proxy -- "Forwards with the credential;<br/>streams the answer [HTTPS 443]" --> model

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style broker fill:none,stroke:#438dd5,stroke-dasharray:6 3
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lk["Component in this container"]:::component
    lc["Other container of the system"]:::container
    lt["Third-party container:<br/>deployed, not built"]:::thirdparty
    le["External software system"]:::external
    la["A"] -- "Call [technology]" --> lb["B"]
    lk ~~~ lc ~~~ lt ~~~ le ~~~ la
  end
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  classDef plain fill:none,stroke:#888888
  class la,lb plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

Modules:[^code]

| Module | Responsibility |
| --- | --- |
| `internal/tokens/` | Issues run tokens (`rtk_…`) and revokes them. Stores only the SHA-256 hash |
| `internal/proxy/` | Checks the run token, replaces it with the real credential, streams the request and the answer, writes a `CredentialUseRecord` |
| `migrations/`, `queries/` | The `credential_broker` schema and its queries |
| `tests/security/` | The credential probe: proves that sandbox code cannot read the credential |

The sandbox never gets the credential. A rejected run token (missing, unknown, expired, revoked, or at its request limit) gets `403` `permission_error` with a fixed body and no credential data; an upstream `401` or `403` passes through unchanged (task T202).[^internal-contracts]

### White Box Clients

C4 Component diagrams of the UI and the CLI (one container boundary each).

```mermaid
flowchart LR
  user["<b>User</b><br/>[Person]"]:::person
  capi["<b>control-api</b><br/>[Container: Rust]<br/>public API /v1"]:::container

  subgraph ui["UI [Container: TypeScript, Vite, nginx]"]
    views["<b>Views</b><br/>[Component: TypeScript, src/views/]<br/>start, list (open by ID),<br/>run (live text, state, Stop)"]:::component
    uiapi["<b>API client</b><br/>[Component: generated from OpenAPI, src/api/]<br/>Typed calls to /v1"]:::component
  end

  subgraph cli["CLI [Container: Rust binary]"]
    cmds["<b>Commands</b><br/>[Component: Rust, src/main.rs]<br/>run, list, follow, stop, get; exit codes;<br/>follow resumes with Last-Event-ID"]:::component
    sse["<b>SSE parser</b><br/>[Component: Rust, src/sse.rs]<br/>Splits the event byte stream<br/>into events"]:::component
    cliapi["<b>API client</b><br/>[Component: progenitor, src/gen/]<br/>Typed calls to /v1"]:::component
  end

  user -- "Starts, follows, stops runs<br/>[web browser]" --> views
  user -- "Runs commands<br/>[terminal]" --> cmds
  views -- "Calls" --> uiapi
  views -- "Follows a run<br/>[EventSource, SSE]" --> capi
  uiapi -- "Calls /v1<br/>[HTTP JSON]" --> capi
  cmds -- "Calls" --> cliapi
  cmds -- "Parses event bytes" --> sse
  cliapi -- "Calls /v1<br/>[HTTP JSON, SSE byte stream]" --> capi

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style ui fill:none,stroke:#438dd5,stroke-dasharray:6 3
  style cli fill:none,stroke:#438dd5,stroke-dasharray:6 3
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lp["Person"]:::person
    lk["Component in this container"]:::component
    lc["Other container of the system"]:::container
    la["A"] -- "Call [technology]" --> lb["B"]
    lp ~~~ lk ~~~ lc ~~~ la
  end
  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
  classDef plain fill:none,stroke:#888888
  class la,lb plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

* UI (`apps/ui/src/`): `views/` with `start`, `list` (with an open-by-ID field), and `run` (live text, state, Stop); `api/gen/` is the client generated from the OpenAPI contract.[^code]
* CLI (`apps/cli/src/`): `main.rs` (commands and exit codes), `sse.rs` (event stream with `Last-Event-ID` resume), `gen/` (the client generated by progenitor).[^code]
* Exit codes of the CLI: `0` completed, `2` stopped, `3` failed, `1` usage, configuration, API, or connection error.[^internal-contracts]

[^plan]: plan.md Technical Context, Project Structure: slices, no root workspace, databases, collector
[^internal-contracts]: internal-contracts.md (T202): RunWorkflow, ingest, token API, model proxy 403, runner, CLI exit codes
[^control-api-contract]: control-api main.tsp /v1/runs: public API of the UI and the CLI
[^data-model]: data-model.md Run and OutputChunk: states, seq, final states
[^code]: Source at 35623a2 (services/, apps/, libs/, tools/): module headers, UI views, CLI files
[^service-yaml]: services/*/service.yaml purpose: role of control-api, agent-runtime, credential-broker
[^control-api-internal]: control-api internal/: http (public API; run limit in http/runs.rs), store, reconcile.rs
[^network-policies]: network-policies.yaml (T188, T190): ports 7233, 8080, 8081, 5432, 6443, 4318
[^c4-notation]: C4 model: Notation (element type, technology, legend)
