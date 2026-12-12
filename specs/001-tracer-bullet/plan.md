# Implementation Plan: Tracer Bullet — End-to-End Run

**Branch**: `001-tracer-bullet` | **Date**: 2026-12-08 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/001-tracer-bullet/spec.md`

## Summary

Build the thinnest path through every framework layer: a user starts a run from a web UI or a
CLI, the prompt goes through a public API to a Temporal workflow, the workflow runs an agent
runner in a Kata microVM, the runner reaches the model only through a credential broker that
holds the credential, and the answer streams back live. Users can list, follow, and stop runs.
Rust services, a TypeSpec API contract, and TypeScript for the sandbox runner and the UI.
Details: [research.md](research.md).

## Technical Context

**Language/Version**: Rust (stable, edition 2024) for services and CLI; TypeScript 7 on Node 24
for the sandbox runner and the UI; TypeSpec 1.18 for the public API.

**Primary Dependencies**: temporalio-sdk / temporalio-client 1.4.0, tokio 1.54, axum 0.8,
sqlx 0.9, kube 5.3, reqwest 0.13, progenitor 0.17, tracing + OpenTelemetry;
runner: @anthropic-ai/sdk 1.18.0 (test, prod) and @anthropic-ai/claude-agent-sdk 0.3.x (dev), research R3; Vite 8.

**Storage**: PostgreSQL 16.6: databases `control_api` and `credential_broker`, each with a
migration role and a least-privilege runtime role; row-level security on `owner_id`; column
grants; Temporal databases separate.

**Linting**: rustfmt and clippy; for TypeScript, Oxlint with type-aware rules (oxlint-tsgolint),
Prettier, and strict `tsc` (research R9a).

**Testing**: cargo test, Temporal SDK test environment and replay tests, vitest, contract tests
with generated clients, CLI-driven end-to-end tests in `tools/e2e/`, Playwright 1.65 browser tests
for UI scenarios in `apps/ui/tests/e2e/`, mock model server by default.

**Target Platform**: Linux containers on k3s v1.36 (dev on `k3s-apps` via ArgoCD, ADR-0019); sandboxes on Kata
(`kata-qemu-runtime-rs`).

**Project Type**: distributed web service: three services, one sandbox runner, a web UI, a CLI.

**Performance Goals**: set by evals and a rubric (research R13): time to first output, stop
latency, runs per node.

**Constraints**: idle services hold no per-run compute; per-run memory includes the microVM;
budgets recorded in each `service.yaml`.

**Scale/Scope**: single user; a configured maximum of running runs per environment; one node per
environment (8 CPU, ~15 GiB).

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Check | Pre | Post |
| --- | --- | --- | --- |
| I. Zero-knowledge credential | Only the broker holds the credential; sandbox has a run token; egress only to the broker; probe test (FR-013); audit records | Pass | Pass |
| II. Durable execution | Run = Temporal workflow; idempotent activities keyed by run ID; heartbeat with `lastSeq`; replay tests | Pass | Pass |
| III. Multi-agent composition | Not used in this feature (out of scope) | N/A | N/A |
| IV. Isolation by default | One Kata pod per run; default-deny network, non-root, read-only root, no service account token; least-privilege database roles with RLS and CLS | Pass | Pass (dev risk: R6) |
| V. Real-time control | API first (TypeSpec); UI and CLI from generated clients; stop is a durable signal | Pass | Pass |
| VI. Efficiency by budget | Eval harness and budgets per `service.yaml`; CI regression gate; pod deleted when run ends | Pass | Pass (no CPU budget per run: see Complexity Tracking) |
| VII. Test-first, observable | Tests before code in tasks; mock model by default; OpenTelemetry with run ID correlation; metrics carry no run ID; they correlate to runs through traces and logs (ADR-0018); no secrets in telemetry; the sandbox runner exports nothing itself (no egress, FR-011): agent-runtime emits its JSON-line events as logs, metrics, and spans of the run (FR-016) | Pass | Pass |
| VIII. Externalized config | All values from environment; no host names, names, or limits in code; queries in `.sql` files loaded with `query_file!`, bind parameters only, CI check for SQL in Rust code; one image per environment; Kustomize overlays emit env vars only | Pass | Pass |
| IX. Vertical slices | Three services with own databases and published contracts; no shared private code; `libs/` technical only; each Rust component is its own Cargo project; each Rust service uses `libs/telemetry` by version tag, so a slice moves without code changes; the clients (UI, CLI) emit no telemetry (FR-016) | Pass | Pass (see Complexity Tracking) |
| Constraints | Temporal, Claude, Kata; dev/test/prod; subscription token rejected in test and prod | Pass | Pass (dev risk: R4; test uses the mock model: see Complexity Tracking) |

No unjustified violation. Two open risks are tracked in research: R4 (subscription token through
a proxy) and R6 (Kata in dev: resolved by T009; dev moved from the WSL2 distro to `k3s-apps`, ADR-0019).

## Project Structure

### Documentation (this feature)

```text
specs/001-tracer-bullet/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── control-api-v1.tsp
│   └── internal-contracts.md
└── tasks.md             # /speckit-tasks
```

### Source Code (repository root)

```text
services/
├── control-api/                   # public API, run store, SSE, ingest
│   ├── service.yaml
│   ├── api/v1/main.tsp            # → OpenAPI 3
│   ├── cmd/control-api/main.rs
│   ├── internal/                  # domain/, http/, store/, temporal/
│   ├── migrations/
│   ├── queries/                   # one .sql file per query
│   ├── tests/{contract,integration}/
│   └── deploy/{base,overlays/{dev,test,prod}}/
├── agent-runtime/                 # Temporal worker, sandbox adapter, runner image
│   ├── service.yaml
│   ├── api/v1/                    # workflow contract, runner process contract
│   ├── cmd/worker/main.rs
│   ├── internal/                  # workflows/, activities/, sandbox/
│   ├── runner/                    # TypeScript agent runner (package.json, src/, tests/)
│   ├── tests/{integration,replay}/
│   └── deploy/{base,overlays/{dev,test,prod}}/
└── credential-broker/             # model proxy, run tokens, audit
    ├── service.yaml
    ├── api/v1/
    ├── cmd/credential-broker/main.rs
    ├── internal/                  # proxy/, tokens/, audit/
    ├── migrations/
    ├── queries/
    ├── tests/{contract,integration,security}/
    └── deploy/{base,overlays/{dev,test,prod}}/
libs/
└── telemetry/                     # Rust: tracing + OpenTelemetry, config loading; versioned, consumed by tag
apps/
├── ui/                            # TypeScript + Vite, client generated from OpenAPI;
│                                  #   Containerfile, deploy/{base,overlays}
└── cli/                           # Rust, client generated by progenitor
deploy/
└── environments/
    ├── base/                      # default-deny network policies shared by all environments
    └── {dev,test,prod}/           # Temporal, PostgreSQL, access rules, ArgoCD apps
tools/
├── e2e/                           # CLI-driven scenarios, mock model server
├── checks/                        # CI checks, e.g. no SQL text in Rust code
└── evals/                         # budget measurements
```

**Structure Decision**: the layout of ADR-0009. No root Cargo workspace: each service, the CLI,
and `libs/telemetry` is its own Cargo project, built on its own (Principle IX). Rust crates map `cmd/<binary>/main.rs` to
`[[bin]]` targets and `internal/` to the crate library path, so the ADR-0009 directory names stay
unchanged.

## Complexity Tracking

| Item | Why needed | Simpler alternative rejected because |
| --- | --- | --- |
| One PostgreSQL server per environment hosts the databases of control-api, credential-broker, and Temporal | Fits the CPU and memory goal on one 8-CPU node | One server per service triples the memory cost. Separate databases and roles keep data private per service; a service can move to its own server by a configuration change. |
| Run output passes through control-api's database, not through Temporal | Keeps workflow history small and lets clients reconnect | Per-token signals grow history without bound. |
| The sandbox runner has a memory budget per run (`run_memory_mib`) but no CPU budget per run (Constitution VI: "each component … CPU and memory budgets") | Research R13 leaves run CPU out: it measures memory per running run only. With the mock model, a running run is mostly idle streaming, so its CPU says little about a real run. The microVM processes run on the node; the harness sees them only through the node delta or a node shell, and the test runner has no node shell. The configured sandbox CPU limit (`AGENT_RUNTIME_SANDBOX_CPU_LIMIT`, agent-runtime overlays) caps each run. Decision: 2026-12-10, owner. | A measured `run_cpu_millicores` budget from the node CPU delta: node CPU noise (about 200 m idle on dev) is larger than the CPU of a mock run, so the gate would fail on noise or need a tolerance that hides regressions. Revisit with a real-model load profile. |
| test uses the mock model and a random credential, not an Anthropic API key (Constitution Constraints: "test and prod: Anthropic API keys"); the real provider path (`x-api-key` to `https://api.anthropic.com`) first runs in prod | The test broker overlay (`services/credential-broker/deploy/overlays/test/kustomization.yaml`) sends the upstream to the test-only mock model; the credential Secret holds a random value (`deploy/environments/test/README.md`, step 4). Tests never call a live model by default (Constitution VII), and the budget gate on test needs the mock model (`tools/evals/README.md`). Research R4: the `x-api-key` header path was not tested live. Decision: 2026-12-10, T191 option (b). Risk: a fault in the API-key path (header, upstream URL, key) shows first in prod. | An opt-in live check in test (T191 option a): one short run through `api.anthropic.com` with the test API key, outside the default e2e path. Not taken now; revisit before the first prod deploy. |
| The credential information flow (Constitution I: an agent cannot read the credential) has no formal check (Constitution VII, 3.1.0: each credential property needs one). Open gap from the 3.1.0 migration plan, item 5. | Spec 002 defers User Story 4 (credential information flow, FR-008) to a later feature. Until then the credential probe test is the evidence (FR-013; `tools/e2e/us1_start_stream.sh`, scenario 11). The spec 002 coverage list (`tools/verification/properties.yaml`) shows the P-CRED properties as not covered (spec 002 T087). Recorded 2026-12-12 (spec 002, T075). | A formal information-flow model now: it needs a model of the sandbox, the broker proxy, and the platform boundary. That is the scope of the later feature, not of the tracer bullet. Close this row when that feature adds the check. |
| CLOSED 2026-12-12 (spec 002, T095). The audit property P-AUDIT-03 (no credential use record stays `pending` longer than the configured age) had no formal check (Constitution VII, 3.1.0). Open gap from the 3.1.0 migration plan, item 5; recorded by spec 002 T098. | Closed by a product step: the credential-broker audit sweeper (`services/credential-broker/internal/sweep.rs`, migration `0006_credential_use_sweep.sql`) ends each `pending` record older than `INVARIANT_MAX_PENDING_AGE_SECONDS` − `BROKER_AUDIT_SWEEP_INTERVAL_SECONDS` − 5 s with outcome `unknown_result`. The model check `quint-safety-run-audit` covers P-AUDIT-03 with seeded defects; the conformance check `mbt-run-tokens` drives the real sweep; status `conformance_checked` (spec 002 `tools/verification/properties.yaml`). The invariant probe stays as the runtime form. Decision: 2026-12-12, project owner ("add a sweeper"). | The runtime monitor alone (decision of 2026-12-12, spec 002 T074): a deviation from Constitution VII; replaced by the sweeper. |
