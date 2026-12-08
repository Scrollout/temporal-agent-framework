# Research: Tracer Bullet — End-to-End Run

**Feature**: [spec.md](spec.md) | **Plan**: [plan.md](plan.md) | **Date**: 2026-12-08

Versions were checked on 2026-12-08 against crates.io, npm, and GitHub releases.

## R1. Language stack

- **Decision**: Rust for services and the CLI; TypeSpec for the public API contract; TypeScript
  for the agent runner and the UI.
- **Rationale**: the project owner chose this stack. Rust gives the lowest CPU and memory use for
  long-running services (Principle VI). TypeSpec gives one source for the API contract, from which
  OpenAPI and clients are generated (Principle V). The Claude Agent SDK exists for TypeScript and
  Python only, so the code inside the sandbox is TypeScript.
- **Alternatives considered**: Go + TypeScript; TypeScript only; Python + TypeScript.

## R2. Temporal SDK for Rust

- **Decision**: `temporalio-sdk` and `temporalio-client` 1.4.0.
- **Rationale**: the official Temporal Rust SDK (repository `temporalio/sdk-rust`) is at 1.x and
  released 1.4.0 on 2026-12-07. The same Rust core powers the TypeScript, Python, .NET, and Ruby
  SDKs. Server pin: Temporal Server v1.32.3 (ADR-0011).
- **Alternatives considered**: the TypeScript SDK for the worker — rejected, because the owner
  chose Rust for services and Node uses more memory.

## R3. Agent runner inside the sandbox

- **Decision**: a small TypeScript program using `@anthropic-ai/claude-agent-sdk` (0.3.x) on
  Node 24. It reads the prompt, streams the answer, and writes events as JSON lines to stdout.
- **Rationale**: later features need the built-in tools, handoff, and subagents of the Agent SDK;
  the tracer bullet uses the same runner so the code is kept, not replaced. For this feature the
  runner enables no tools.
- **Alternatives considered**: direct Messages API calls from Rust — rejected, because later
  features would replace them, which defeats the tracer bullet.

## R4. Credential delegation (zero knowledge)

- **Decision**: a `credential-broker` service is the only holder of the credential. The sandbox
  gets `ANTHROPIC_BASE_URL` pointing at the broker and a run-scoped token in place of a real key.
  The broker checks the run token, swaps it for the real credential, forwards the request, and
  writes an audit record. The run token expires and is revoked when the run ends.
- **Rationale**: satisfies Principle I and FR-011 to FR-014. A network policy allows sandbox
  egress only to the broker. The credential lives only in a Kubernetes Secret mounted into the
  broker.
- **Credential types**: an API key (test, prod) is sent upstream as `x-api-key`. A subscription
  token (dev) is sent as a bearer token. **Open risk**: the exact headers that the provider needs
  for a subscription token through a proxy are not verified; a contract test in dev proves it
  (task in Phase 2). If it fails: dev uses an API key, and ADR-0002 needs an update.
- **Alternatives considered**: credential injected into the sandbox — violates Principle I.

## R5. Streaming output to clients

- **Decision**: the runner writes JSON-line events to stdout. An activity in `agent-runtime`
  follows the sandbox pod log stream through the Kubernetes API and forwards events in batches to
  the internal ingest endpoint of `control-api`. `control-api` stores chunks in its own database
  and pushes them to clients with Server-Sent Events (SSE).
- **Rationale**: output is stored, so "output so far" survives reconnects and restarts (FR-007).
  The workflow history holds only state changes, not tokens, which keeps history small.
  The activity heartbeats its last forwarded sequence number; after a worker restart, the retried
  activity reattaches to the same pod and continues from that number (FR-010).
- **Live fan-out**: when chunks are stored, control-api sends a PostgreSQL `NOTIFY` on a per-run
  channel; each open SSE connection listens and reads the new chunks through its RLS-scoped
  session. The notification carries no data.
- **Alternatives considered**: per-token signals to the workflow — rejected (history growth);
  WebSockets — rejected (SSE is simpler and one-way is enough).

## R6. Sandbox

- **Decision**: one Kubernetes pod per run with `runtimeClassName` from configuration (default
  `kata-qemu-runtime-rs`), no service account token, read-only root filesystem, non-root user,
  CPU and memory limits from configuration, and a network policy that allows egress only to the
  broker.
- **Rationale**: ADR-0004 (all agent work in microVMs), ADR-0012 (Kata installed and tested on
  both clusters), Principle IV (deny by default). k3s ships a network policy controller.
- **Open risk**: Kata inside k3d (dev) is not verified. If it fails: dev runs k3s in a local
  virtual machine (ADR-0012).

## R7. Public API contract

- **Decision**: TypeSpec 1.18 (`@typespec/http`, `@typespec/openapi3`) in
  `services/control-api/api/v1/`. It emits OpenAPI 3. Clients are generated: Rust (progenitor
  0.17) for the CLI, TypeScript for the UI.
- **Rationale**: one contract, two generated clients, so UI and CLI parity is enforced at build
  time (FR-008).

## R8. Service stack (Rust)

- **Decision**: tokio 1.54, axum 0.8 (HTTP and SSE), sqlx 0.9 (PostgreSQL, bind parameters only,
  migrations), kube 5.3 (Kubernetes API), reqwest 0.13 (HTTP client and broker upstream),
  `tracing` with OpenTelemetry export.
- **Rationale**: common, maintained crates with async support; sqlx enforces bind parameters
  (CWE-89, Principle VIII).
- **Queries outside the code**: each SQL query is a `.sql` file in `services/<service>/queries/`.
  Rust code loads it with sqlx `query_file!`, which checks the SQL against the schema at build
  time and enforces bind parameters. Rust source files contain no SQL text. The schema is in
  `migrations/*.sql`. A CI check fails if SQL text appears in Rust source files (Principle VIII:
  queries are not hardcoded).

## R9. UI

- **Decision**: TypeScript 7 with Vite 8, no UI framework. Three views: run list, start form, run
  view with live output and a stop button. Served as static files from its own container.
- **Rationale**: the thinnest UI that meets the spec. A framework can come later.

## R9a. TypeScript linting

- **Decision**: Oxlint 1.97 with oxlint-tsgolint 7.0 (`oxlint --type-aware`), Prettier, and strict
  `tsc`. No ESLint.
- **Rationale**: typescript-eslint 8.75 supports TypeScript below 6.1 only; it cannot support
  TypeScript 7 until TypeScript 7 publishes an API (typescript-eslint issue #10940). tsgolint runs
  type-aware rules on typescript-go, the TypeScript 7 compiler, and covers 61 of 63
  typescript-eslint type-aware rules (e.g. `no-floating-promises`).
- **Alternatives considered**: typescript-eslint with TypeScript 6 side by side — two compilers
  and possible type drift; waiting — no date.

## R10. Storage

- **Decision**: PostgreSQL 16.6 (ADR-0011). Each service that stores data has its own database and
  its own role: `control_api` (runs, output chunks), `credential_broker` (run tokens, audit
  records). Temporal has its own databases. In this feature one PostgreSQL server per environment
  hosts all of them.
- **Rationale**: no service can read another service's data (Principle IX). One server keeps the
  footprint small; see Complexity Tracking in the plan.
- **Access control inside each database**: a migration role owns the schema; the runtime role has
  least privilege. Row-level security on `owner_id` for runs and output (one fixed owner from
  configuration until sign-in exists). Column-level `GRANT`s limit updates, make audit records
  append-only, and hide `token_hash` behind a check function. Details:
  [data-model.md](data-model.md#data-ownership-and-access-control).
- **Rationale for doing it now**: the tracer-bullet code is kept; adding ownership after sign-in
  would change the schema and every query.

## R11. Testing

- **Decision**:
  - Rust: `cargo test`; workflow tests with the SDK test environment; replay tests for workflow
    changes.
  - TypeScript: vitest.
  - Contract tests: generated clients against the running service.
  - End-to-end: scripted CLI scenarios in `tools/e2e/`.
  - UI end-to-end: Playwright (`@playwright/test` 1.65) browser tests in `apps/ui/tests/e2e/`.
  - Model calls go to a mock model server by default (Principle VII); a live-model test runs only
    when enabled in configuration.
  - Credential test (FR-013): a canary credential in the broker; a probe mode in the runner tries
    to find it (environment, files, process memory, direct egress); the test then searches
    output, logs, traces, and history for it. Any hit fails the build.

## R12. Deployment

- **Decision**: Kustomize `deploy/base` and `deploy/overlays/{dev,test,prod}` per service;
  Temporal via the official Temporal Helm chart in the root `deploy/`; ArgoCD applications for
  test (k3s-ci) and prod (k3s-apps); k3d for dev. Database migrations run as one-off Kubernetes
  Jobs (factor XII).

## R13. Budgets

- **Decision**: no numbers in this plan. An eval harness in `tools/evals/` measures: idle CPU and
  memory per service, memory per running run (including the microVM), time to first output, and
  stop latency. A rubric turns the first measurements into budgets in each `service.yaml`; CI
  fails on a regression beyond the tolerance.
