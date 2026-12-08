---

description: "Task list for 001-tracer-bullet"
---

# Tasks: Tracer Bullet — End-to-End Run

**Input**: Design documents from `/specs/001-tracer-bullet/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: Included. The constitution (Principle VII) requires tests first; each test task MUST
fail before its implementation task starts.

**Organization**: Tasks are grouped by user story so each story can be built and tested on its
own.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependency on an open task)
- **[Story]**: User story from spec.md (US1–US4)
- Paths follow the plan's structure (ADR-0009)

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Repository skeleton and toolchains

- [ ] T001 Create the Rust workspace in `Cargo.toml` with members `services/control-api`, `services/agent-runtime`, `services/credential-broker`, `libs/telemetry`, `apps/cli`; pin the Rust toolchain in `rust-toolchain.toml`
- [ ] T002 [P] Create crate skeletons with `[[bin]]` at `cmd/<binary>/main.rs` and `[lib]` at `internal/lib.rs` in `services/control-api/Cargo.toml`, `services/agent-runtime/Cargo.toml`, `services/credential-broker/Cargo.toml`
- [ ] T003 [P] Create `service.yaml` (owner, purpose, task queues, API versions, budgets placeholder, dependencies) in each of `services/control-api/`, `services/agent-runtime/`, `services/credential-broker/`
- [ ] T004 [P] Initialize the TypeScript runner package (Node 24, TypeScript 7, `@anthropic-ai/claude-agent-sdk`, vitest) in `services/agent-runtime/runner/package.json`
- [ ] T005 [P] Initialize the UI package (Vite 8, TypeScript 7, vitest) in `apps/ui/package.json`
- [ ] T006 [P] Initialize the TypeSpec package (`@typespec/compiler`, `@typespec/http`, `@typespec/openapi3` 1.18) in `services/control-api/api/v1/package.json`; copy `specs/001-tracer-bullet/contracts/control-api-v1.tsp` to `services/control-api/api/v1/main.tsp`
- [ ] T007 [P] Configure rustfmt, clippy, eslint, and prettier in `rustfmt.toml`, `.clippy.toml`, `apps/ui/eslint.config.js`, `services/agent-runtime/runner/eslint.config.js`
- [ ] T008 Create the CI pipeline skeleton (build, lint, test per component; one image per service, tagged by digest) in `.github/workflows/ci.yml`

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Risk spikes, platform, shared contracts, data stores, credential path, and the run
workflow skeleton. No user story starts before this phase is complete.

### Risk spikes (do first)

- [ ] T009 Verify Kata in k3d: create a k3d cluster, install kata-deploy with `k8sDistribution: k3s`, run the `kata-qemu-runtime-rs` test pod; record the result in `specs/001-tracer-bullet/research.md` (R6); if it fails, write the local k3s VM setup in `deploy/environments/dev/README.md`
- [ ] T010 Verify the subscription token through a proxy (research R4): a minimal reverse proxy that swaps the header, one call from the Agent SDK; record the needed headers in `specs/001-tracer-bullet/research.md`; if it fails, record that dev uses an API key and flag ADR-0002 for update

### Platform

- [ ] T011 Write the dev platform for k3d (Temporal v1.32.3 Helm values, PostgreSQL 16.6, kata-deploy) in `deploy/environments/dev/`
- [ ] T012 [P] Write the test and prod platform overlays (same pins, ArgoCD Applications for `k3s-ci` and `k3s-apps`) in `deploy/environments/test/` and `deploy/environments/prod/`
- [ ] T013 [P] Write the default-deny network policies (sandbox egress only to credential-broker; internal APIs only from their callers) in `deploy/environments/base/network-policies.yaml`

### Shared libraries and contracts

- [ ] T014 [P] Implement configuration loading from environment variables (fail on missing values; no defaults for hosts or names) and tracing + OpenTelemetry setup with run ID correlation and secret redaction in `libs/telemetry/src/lib.rs`
- [ ] T015 Generate OpenAPI from `services/control-api/api/v1/main.tsp` into `services/control-api/api/v1/openapi.yaml`; add the generation step to CI
- [ ] T016 [P] Generate the Rust client with progenitor in `apps/cli/build.rs` and the TypeScript client in `apps/ui/src/api/` from `services/control-api/api/v1/openapi.yaml`
- [ ] T017 [P] Publish the internal contracts (workflow, ingest, broker, runner process) from `specs/001-tracer-bullet/contracts/internal-contracts.md` into `services/agent-runtime/api/v1/README.md`, `services/control-api/api/v1/internal.md`, `services/credential-broker/api/v1/README.md`
- [ ] T018 [P] Implement the CI check that fails on SQL text in Rust source files in `tools/checks/no-sql-in-code.sh`

### Data stores (RLS and CLS)

- [ ] T019 [P] Write the access tests for `control_api` (owner A cannot see owner B rows; no `app.owner_id` → 0 rows; forbidden column updates fail; no update/delete on chunks) in `services/control-api/tests/integration/access_control.rs` — cite data-model.md "Data ownership and access control"
- [ ] T020 [P] Write the access tests for `credential_broker` (runtime role cannot read `token_hash`; audit is insert-only) in `services/credential-broker/tests/integration/access_control.rs` — cite data-model.md "Data ownership and access control"
- [ ] T021 Write the `control_api` migrations: tables for Run (data-model.md Run.id, Run.owner_id, Run.prompt, Run.state, Run.failure_reason, Run.created_at, Run.ended_at, Run.last_seq) and OutputChunk (data-model.md OutputChunk.run_id, OutputChunk.owner_id, OutputChunk.seq, OutputChunk.text, OutputChunk.created_at), roles, RLS policies, and column grants in `services/control-api/migrations/`
- [ ] T022 [P] Write the `credential_broker` migrations: RunToken (data-model.md RunToken.token_hash, RunToken.run_id, RunToken.expires_at, RunToken.revoked_at, RunToken.request_limit, RunToken.request_count), CredentialUseRecord (data-model.md CredentialUseRecord.id, CredentialUseRecord.run_id, CredentialUseRecord.at, CredentialUseRecord.upstream_status, CredentialUseRecord.outcome), roles, grants, and the `SECURITY DEFINER` token check function in `services/credential-broker/migrations/`
- [ ] T023 [P] Write the migration Job manifests (factor XII) in `services/control-api/deploy/base/migrate-job.yaml` and `services/credential-broker/deploy/base/migrate-job.yaml`

### Credential path (Principle I — needed by every run)

- [ ] T024 [P] Write broker contract tests (token issue and revoke; proxy rejects missing, expired, revoked, and over-limit tokens with no credential data in the body; audit record per request) in `services/credential-broker/tests/contract/broker_api.rs`
- [ ] T025 [P] Write the mock model server (streams fixed text; records received headers) in `tools/e2e/mock-model/`
- [ ] T026 Implement the run token API (hash only stored; expiry and request limit from configuration; idempotent revoke) using `services/credential-broker/queries/*.sql` in `services/credential-broker/internal/tokens/`
- [ ] T027 Implement the model proxy (check token via the check function, swap in the credential by type `api_key` or `subscription_token`, stream responses through, write CredentialUseRecord) in `services/credential-broker/internal/proxy/`
- [ ] T028 Implement startup rules (load the credential from the mounted Secret; reject `subscription_token` when configuration forbids it, per data-model.md "Delegated credential") in `services/credential-broker/cmd/credential-broker/main.rs`
- [ ] T029 [P] Write the broker Kustomize base and overlays (Secret mount only in the broker) in `services/credential-broker/deploy/`

### Agent runner and workflow skeleton

- [ ] T030 [P] Write runner tests (reads the prompt file, emits `chunk`/`done`/`error` JSON lines, exit codes, no tools enabled) against the mock model in `services/agent-runtime/runner/tests/runner.test.ts`
- [ ] T031 Implement the runner per the runner process contract in `services/agent-runtime/runner/src/main.ts`; add its container image build in `services/agent-runtime/runner/Containerfile`
- [ ] T032 [P] Write workflow tests with the SDK test environment (happy path, provider failure → `failed`, token always revoked) in `services/agent-runtime/tests/integration/run_workflow.rs`
- [ ] T033 Implement `RunWorkflow` (input `{ runId, ownerId, prompt }`; calls issueRunToken → executeInSandbox → revokeRunToken; query `state`) in `services/agent-runtime/internal/workflows/run.rs`
- [ ] T034 Implement the activities `issueRunToken` (writes the per-run Secret, returns its name) and `revokeRunToken` in `services/agent-runtime/internal/activities/token.rs`
- [ ] T035 Implement the sandbox adapter (pod `run-<runId>`, runtime class, limits, non-root, read-only root, no service account token, all from configuration) in `services/agent-runtime/internal/sandbox/pod.rs`
- [ ] T036 Implement the worker entry point (task queue from configuration) in `services/agent-runtime/cmd/worker/main.rs`; add Kustomize base and overlays in `services/agent-runtime/deploy/`

### Credential secrecy proof (FR-013)

- [ ] T037 Write the credential probe test: the runner in probe mode searches environment, files, process memory, and direct egress for a canary credential; then search output, logs, traces, and workflow history for it; any hit fails, in `services/credential-broker/tests/security/credential_probe.rs`

**Checkpoint**: platform up, credential path proven, a run can execute in a sandbox from a test.

---

## Phase 3: User Story 1 — Start a run and see the answer live in the UI (Priority: P1) 🎯 MVP

**Goal**: start a run in the UI and watch the answer stream to `completed`.

**Independent Test**: quickstart scenarios 1 and 2.

### Tests for User Story 1

- [ ] T038 [P] [US1] Contract tests for `POST /v1/runs` (201; 400 for empty prompt per data-model.md Run.prompt; 429 above the maximum per FR-007b), `GET /v1/runs/{id}`, `GET /v1/runs/{id}/output`, and the SSE `events` stream in `services/control-api/tests/contract/runs_api.rs`
- [ ] T039 [P] [US1] Contract tests for the ingest API (duplicate `seq` ignored per data-model.md OutputChunk.seq; 409 after a final state; final state written once per data-model.md Run.state, Run.ended_at) in `services/control-api/tests/contract/ingest_api.rs`
- [ ] T040 [P] [US1] Activity test for `executeInSandbox` (forwards chunks in order, reports `completed`) in `services/agent-runtime/tests/integration/execute_in_sandbox.rs`
- [ ] T041 [P] [US1] UI tests (start form rejects empty prompt; run view appends streamed chunks; shows final state) in `apps/ui/tests/run.test.ts`

### Implementation for User Story 1

- [ ] T042 [P] [US1] Write the run and chunk queries (insert run, get run, count running, append chunks idempotently, read chunks after seq, set final state once) in `services/control-api/queries/runs/*.sql` and `services/control-api/queries/chunks/*.sql`
- [ ] T043 [US1] Implement the run store with `query_file!`, setting `app.owner_id` per transaction (data-model.md Run.owner_id, OutputChunk.owner_id) in `services/control-api/internal/store/`
- [ ] T044 [US1] Implement `POST /v1/runs` (validate data-model.md Run.prompt; enforce the configured maximum of running runs; create Run with id per data-model.md Run.id; start `RunWorkflow` with `ownerId`) in `services/control-api/internal/http/runs.rs`
- [ ] T045 [US1] Implement `GET /v1/runs/{id}`, `GET /v1/runs/{id}/output`, and the SSE `events` endpoint (chunk and state events; ends after the final state; PostgreSQL LISTEN/NOTIFY for live fan-out) in `services/control-api/internal/http/runs_read.rs`
- [ ] T046 [US1] Implement the ingest endpoints with service authentication and `X-Owner-Id` in `services/control-api/internal/http/ingest.rs`
- [ ] T047 [US1] Implement `executeInSandbox` (create pod, follow the log stream, batch-forward chunks, heartbeat data-model.md Run.last_seq) and `reportState` in `services/agent-runtime/internal/activities/sandbox.rs`
- [ ] T048 [US1] Implement the control-api entry point, Kustomize base and overlays in `services/control-api/cmd/control-api/main.rs` and `services/control-api/deploy/`
- [ ] T049 [P] [US1] Implement the UI start form and run view (live stream via EventSource; readable failure reason per data-model.md Run.failure_reason) in `apps/ui/src/views/start.ts` and `apps/ui/src/views/run.ts`
- [ ] T050 [P] [US1] Write the UI container (static files) and its Kustomize manifests in `apps/ui/Containerfile` and `apps/ui/deploy/`
- [ ] T051 [US1] End-to-end scenarios 1, 2, and 10 against the mock model in `tools/e2e/us1_start_stream.sh`

**Checkpoint**: MVP — a run starts in the UI and streams to completion.

---

## Phase 4: User Story 2 — Stop a running run (Priority: P2)

**Goal**: stop a streaming run; output so far stays; state `stopped`.

**Independent Test**: quickstart scenarios 3 and 4.

### Tests for User Story 2

- [ ] T052 [P] [US2] Contract tests for `POST /v1/runs/{id}/stop` (running → `stopped`; final run unchanged; idempotent) in `services/control-api/tests/contract/stop_api.rs`
- [ ] T053 [P] [US2] Workflow test: `stop` signal cancels `executeInSandbox`, pod deleted, token revoked, final state `stopped`, no chunk accepted afterwards in `services/agent-runtime/tests/integration/stop.rs`

### Implementation for User Story 2

- [ ] T054 [US2] Handle the `stop` signal in `RunWorkflow` (cancel the activity; report `stopped`) in `services/agent-runtime/internal/workflows/run.rs`
- [ ] T055 [US2] Handle cancellation in `executeInSandbox` (delete the pod; stop forwarding) in `services/agent-runtime/internal/activities/sandbox.rs`
- [ ] T056 [US2] Implement `POST /v1/runs/{id}/stop` (signal the workflow; return the current Run per data-model.md Run.state) in `services/control-api/internal/http/stop.rs`
- [ ] T057 [P] [US2] Add the Stop button and the "already ended" message to `apps/ui/src/views/run.ts`
- [ ] T058 [US2] End-to-end scenarios 3 and 4 in `tools/e2e/us2_stop.sh`

**Checkpoint**: US1 and US2 work on their own.

---

## Phase 5: User Story 3 — Same actions from the CLI (Priority: P3)

**Goal**: the CLI has the same actions as the UI; both see the same runs.

**Independent Test**: quickstart scenarios 5, 6, and 7.

### Tests for User Story 3

- [ ] T059 [P] [US3] Contract tests for `GET /v1/runs` (newest first by data-model.md Run.id; cursor paging; only the session owner's runs) in `services/control-api/tests/contract/list_api.rs`
- [ ] T060 [P] [US3] CLI tests (`run`, `list`, `follow`, `stop`, `get`; `--output json`; exit codes 0/1/2/3) in `apps/cli/tests/cli.rs`

### Implementation for User Story 3

- [ ] T061 [US3] Write the list query in `services/control-api/queries/runs/list_newest.sql` and implement `GET /v1/runs` in `services/control-api/internal/http/runs_list.rs`
- [ ] T062 [US3] Implement the CLI commands with the generated client (API base URL only from configuration) in `apps/cli/src/main.rs`
- [ ] T063 [P] [US3] Add the run list view to `apps/ui/src/views/list.ts`
- [ ] T064 [US3] End-to-end scenarios 5, 6, and 7 in `tools/e2e/us3_cli.sh`

**Checkpoint**: UI and CLI parity proven.

---

## Phase 6: User Story 4 — A run survives a framework failure (Priority: P4)

**Goal**: a worker restart or client reconnect loses no output and repeats none.

**Independent Test**: quickstart scenarios 8 and 9.

### Tests for User Story 4

- [ ] T065 [P] [US4] Integration test: restart the worker mid-run; the retried activity reattaches to pod `run-<runId>` from the heartbeat `lastSeq`; no lost or duplicate chunk in `services/agent-runtime/tests/integration/worker_restart.rs`
- [ ] T066 [P] [US4] Replay test for `RunWorkflow` histories in `services/agent-runtime/tests/replay/run_workflow_replay.rs`
- [ ] T067 [P] [US4] SSE reconnect test with `Last-Event-ID` in `services/control-api/tests/contract/events_reconnect.rs`

### Implementation for User Story 4

- [ ] T068 [US4] Implement reattach-from-heartbeat in `services/agent-runtime/internal/activities/sandbox.rs`
- [ ] T069 [US4] Implement `Last-Event-ID` resume in `services/control-api/internal/http/runs_read.rs`
- [ ] T070 [P] [US4] Reconnect handling in `apps/ui/src/views/run.ts`
- [ ] T071 [US4] End-to-end scenarios 8, 9, 11, and 12 in `tools/e2e/us4_durability.sh`

**Checkpoint**: all stories work on their own.

---

## Phase 7: Polish & Cross-Cutting Concerns

- [ ] T072 [P] Build the eval harness (idle CPU and memory per service, memory per run with microVM, time to first output, stop latency) in `tools/evals/`
- [ ] T073 Run the evals; apply the rubric; record budgets in each `service.yaml`; add the CI regression gate in `.github/workflows/ci.yml`
- [ ] T074 [P] Verify telemetry: each log, metric, and trace carries the run ID and contains no secret; add the check to `tools/e2e/telemetry_check.sh`
- [ ] T075 Deploy to test (`k3s-ci`) through ArgoCD with the same image digests; run all `tools/e2e/` scenarios there (SC-007)
- [ ] T076 [P] Update the OKF bundle with `/okf-generate`: arc42 sections 5 (building blocks) and 6 (runtime: start, stream, stop, restart) from this plan, in `knowledge/architecture/`
- [ ] T077 [P] Fill the AGENTS.md TODO sections (overview, setup, build/test/run, structure) in `AGENTS.md`
- [ ] T078 Run `specs/001-tracer-bullet/quickstart.md` end to end in dev and record the result

---

## Dependencies & Execution Order

### Phase dependencies

- Setup (Phase 1) → Foundational (Phase 2) → User stories (Phases 3–6) → Polish (Phase 7)
- T009 and T010 run first in Phase 2; their results can change T011 and T028.

### User story dependencies

- **US1 (P1)**: after Phase 2. No dependency on other stories.
- **US2 (P2)**: after Phase 2; uses the run view of US1 for the button (T057 after T049).
- **US3 (P3)**: after Phase 2; the UI list view (T063) after T049.
- **US4 (P4)**: after US1 (it hardens the US1 stream path).

### Within each story

- Tests first, and failing → queries → store → endpoints/activities → UI → end-to-end script.

## Parallel Example: User Story 1

```text
T038, T039, T040, T041   # all tests together
T042                     # queries
T049, T050               # UI and its container, while T043–T048 proceed
```

## Implementation Strategy

### MVP first

1. Phase 1 and Phase 2 (risk spikes first).
2. Phase 3 (US1). **Stop and validate** with quickstart scenarios 1, 2, 10.
3. Demo in dev.

### Incremental delivery

- US2 (stop) → US3 (CLI, list) → US4 (durability) → Polish (budgets, test deploy, docs).
- Each story is a commit set that passes its own end-to-end script.
