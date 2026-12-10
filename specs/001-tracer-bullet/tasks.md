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

- [X] T001 Create one independent Cargo project per component (`services/control-api`, `services/agent-runtime`, `services/credential-broker`, `libs/telemetry`, `apps/cli`), each with its own `Cargo.toml` and `Cargo.lock`; `libs/telemetry` is consumed by version tag, never by path; pin the Rust toolchain in each `rust-toolchain.toml`
- [X] T002 [P] Create crate skeletons with `[[bin]]` at `cmd/<binary>/main.rs` and `[lib]` at `internal/lib.rs` in `services/control-api/Cargo.toml`, `services/agent-runtime/Cargo.toml`, `services/credential-broker/Cargo.toml`
- [X] T003 [P] Create `service.yaml` (owner, purpose, task queues, API versions, budgets placeholder, dependencies) in each of `services/control-api/`, `services/agent-runtime/`, `services/credential-broker/`
- [X] T004 [P] Initialize the TypeScript runner package (Node 24, TypeScript 7, `@anthropic-ai/claude-agent-sdk`, vitest) in `services/agent-runtime/runner/package.json`
- [X] T005 [P] Initialize the UI package (Vite 8, TypeScript 7, vitest, `@playwright/test` 1.65) in `apps/ui/package.json`
- [X] T006 [P] Initialize the TypeSpec package (`@typespec/compiler`, `@typespec/http`, `@typespec/openapi3` 1.18) in `services/control-api/api/v1/package.json`; copy `specs/001-tracer-bullet/contracts/control-api-v1.tsp` to `services/control-api/api/v1/main.tsp`
- [X] T007 [P] Configure rustfmt, clippy, Oxlint, and Prettier in `rustfmt.toml`, `.clippy.toml`, `apps/ui/.oxlintrc.json`, `services/agent-runtime/runner/.oxlintrc.json`
- [X] T008 Create the CI pipeline skeleton (build, lint, test per component, each component built on its own from its own directory; one image per service, tagged by digest) in `.github/workflows/ci.yml`

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Risk spikes, platform, shared contracts, data stores, credential path, and the run
workflow skeleton. No user story starts before this phase is complete.

### Risk spikes (do first)

- [X] T009 Verify Kata in k3d: create a k3d cluster, install kata-deploy with `k8sDistribution: k3s`, run the `kata-qemu-runtime-rs` test pod; record the result in `specs/001-tracer-bullet/research.md` (R6); if it fails, write the local k3s VM setup in `deploy/environments/dev/README.md`
- [X] T010 Verify the subscription token through a proxy (research R4): a minimal reverse proxy that swaps the header, one call from the Agent SDK; record the needed headers in `specs/001-tracer-bullet/research.md`; if it fails, record that dev uses an API key and flag ADR-0002 for update

### Platform

- [X] T011 Write the dev platform for k3s in the WSL2 distro `k3s-dev` (Temporal v1.32.3 Helm values, PostgreSQL 16.6, kata-deploy 4.4.0) in `deploy/environments/dev/`
- [X] T012 [P] Write the test and prod platform overlays (same pins, ArgoCD Applications for `k3s-ci` and `k3s-apps`) in `deploy/environments/test/` and `deploy/environments/prod/`
- [X] T013 [P] Write the default-deny network policies (sandbox egress only to credential-broker; internal APIs only from their callers) in `deploy/environments/base/network/network-policies.yaml`
- [X] T014 [P] Write access rules for `control-api` and `apps/ui` (FR-017): dev reachable only on the developer machine (`k3s-dev` distro on localhost); test and prod reachable only from the internal network (no public ingress; network policy by source range from configuration) in `deploy/environments/dev/network/access.yaml`, `deploy/environments/test/network/access.yaml`, `deploy/environments/prod/network/access.yaml` (inside each `network/` kustomization root so ArgoCD syncs it)

### Shared libraries and contracts

- [X] T015 [P] Write tests for configuration loading (a missing value fails startup; no default hosts or names) and telemetry redaction (secrets and credential-shaped values never emitted) in `libs/telemetry/tests/telemetry.rs`
- [X] T016 [P] Implement configuration loading from environment variables (fail on missing values; no defaults for hosts or names) and tracing + OpenTelemetry setup with run ID correlation and secret redaction in `libs/telemetry/src/lib.rs`
- [X] T017 Tag `libs/telemetry` as `telemetry-v0.1.0` and reference the tag (not a path) in the `Cargo.toml` of each service and of `apps/cli`; document the release step in `libs/telemetry/README.md`
- [X] T018 Generate OpenAPI from `services/control-api/api/v1/main.tsp` into `services/control-api/api/v1/openapi.yaml`; add the generation step to CI
- [X] T019 [P] Generate the Rust client with progenitor in `apps/cli/build.rs` and the TypeScript client in `apps/ui/src/api/gen/` from `services/control-api/api/v1/main.tsp` (TypeSpec http-client-js; research R7a); the Rust client from `services/control-api/api/v1/openapi.yaml`
- [X] T020 [P] Publish the internal contracts (workflow, ingest, broker, runner process) from `specs/001-tracer-bullet/contracts/internal-contracts.md` into `services/agent-runtime/api/v1/README.md`, `services/control-api/api/v1/internal.md`, `services/credential-broker/api/v1/README.md`
- [X] T021 [P] Implement the CI check that fails on SQL text in Rust source files in `tools/checks/no-sql-in-code.sh`

### Data stores (RLS and CLS)

- [X] T022 [P] Write the access tests for `control_api` (owner A cannot see owner B rows; no `app.owner_id` → 0 rows; forbidden column updates fail; no update/delete on chunks) in `services/control-api/tests/integration/access_control.rs` — cite data-model.md "Data ownership and access control"
- [X] T023 [P] Write the access tests for `credential_broker` (runtime role cannot read `token_hash`; audit is insert-only) in `services/credential-broker/tests/integration/access_control.rs` — cite data-model.md "Data ownership and access control"
- [X] T024 Write the `control_api` migrations: tables for Run (data-model.md Run.id, Run.owner_id, Run.prompt, Run.state, Run.failure_reason, Run.created_at, Run.ended_at, Run.last_seq) and OutputChunk (data-model.md OutputChunk.run_id, OutputChunk.owner_id, OutputChunk.seq, OutputChunk.text, OutputChunk.created_at), roles, RLS policies, and column grants in `services/control-api/migrations/`
- [X] T025 [P] Write the `credential_broker` migrations: RunToken (data-model.md RunToken.token_hash, RunToken.run_id, RunToken.expires_at, RunToken.revoked_at, RunToken.request_limit, RunToken.request_count), CredentialUseRecord (data-model.md CredentialUseRecord.id, CredentialUseRecord.run_id, CredentialUseRecord.at, CredentialUseRecord.upstream_status, CredentialUseRecord.outcome), roles, grants, and the `SECURITY DEFINER` token check function in `services/credential-broker/migrations/`
- [X] T026 [P] Write the migration Job manifests (factor XII) in `services/control-api/deploy/base/migrate-job.yaml` and `services/credential-broker/deploy/base/migrate-job.yaml`; include the two-login setup per research R10 "Logins" (init script and Secret keys for `<db>_app`, one-time bootstrap for existing databases)

### Credential path (Principle I — needed by every run)

- [X] T027 [P] Write broker contract tests (token issue and revoke; proxy rejects missing, expired, revoked, and over-limit tokens with no credential data in the body; audit record per request) in `services/credential-broker/tests/contract/broker_api.rs`
- [X] T028 [P] Write the mock model server (streams fixed text; returns rate-limit responses on demand; records received headers) in `tools/e2e/mock-model/`
- [X] T029 [P] Write the credential probe test: the runner in probe mode searches environment, files, process memory, and direct egress for a canary credential; then search output, logs, traces, and workflow history for it; any hit fails, in `services/credential-broker/tests/security/credential_probe.rs`
- [X] T030 Implement the run token API (hash only stored; expiry and request limit from configuration; idempotent revoke) using `services/credential-broker/queries/*.sql` in `services/credential-broker/internal/tokens/`
- [X] T031 Implement the model proxy (check token via the check function, swap in the credential by type `api_key` or `subscription_token`, stream responses through, write CredentialUseRecord) in `services/credential-broker/internal/proxy/`
- [X] T032 Implement startup rules (load the credential from the mounted Secret; reject `subscription_token` when configuration forbids it, per data-model.md "Delegated credential") in `services/credential-broker/cmd/credential-broker/main.rs` Also implement the `migrate` argument for the T026 Job: apply the embedded `migrations/` with `sqlx::migrate!` using `DATABASE_URL` (migration login from Secret `<svc>-db-migrate`), then exit 0; the service itself connects only with the `<db>_app` login from Secret `<svc>-db-app` (research R10 "Logins").
- [X] T033 [P] Write the broker Kustomize base and overlays (Secret mount only in the broker) in `services/credential-broker/deploy/`

### Agent runner and workflow skeleton

- [X] T034 [P] Write runner tests (reads the prompt from `RUN_PROMPT`; empty or missing gives an `error` line, emits `chunk`/`done`/`error` JSON lines, exit codes, no tools enabled) against the mock model in `services/agent-runtime/runner/tests/runner.test.ts`; also test probe mode (`RUNNER_MODE=probe`): each surface emits `probe_surface`, a planted credential-shaped string gives a `probe_hit` with location only (never the value), egress emits `probe_egress`, then `done` and exit 0, in `services/agent-runtime/runner/tests/probe.test.ts`
- [X] T035 Add the Agent SDK backend for dev to the runner in `services/agent-runtime/runner/src/agent-sdk.ts` (`RUNNER_BACKEND=agent_sdk`, research R3): `@anthropic-ai/claude-agent-sdk` (pinned), no tools, non-essential traffic off, state under `RUNNER_STATE_DIR`, SDK retries capped per the contract. Done when the T034 and T029 tests pass with both backends, the runner image runs it, and one live call through a local broker with the dev subscription token succeeds
- [X] T095 Implement the runner per the runner process contract with the Messages API backend for test and prod (`RUNNER_BACKEND=messages_api`, research R3): `@anthropic-ai/sdk` (pinned), streaming, no tools, run token only as `x-api-key`, contract retry limits, in `services/agent-runtime/runner/src/{main,config,emit,model,probe}.ts`; container image in `services/agent-runtime/runner/Containerfile`; probe mode per T029.
- [X] T036 [P] Write workflow tests with the SDK test environment (happy path, provider failure → `failed`, token always revoked) in `services/agent-runtime/tests/integration/run_workflow.rs`
- [X] T037 [P] Write the replay test harness for `RunWorkflow` (each story that changes the workflow adds its histories) in `services/agent-runtime/tests/replay/run_workflow_replay.rs`
- [X] T038 Implement `RunWorkflow` (input `{ runId, ownerId, prompt }`; calls issueRunToken → executeInSandbox → revokeRunToken; query `state`) in `services/agent-runtime/internal/workflows/run.rs`
- [X] T039 Implement the activities `issueRunToken` (writes the per-run Secret, returns its name) and `revokeRunToken` in `services/agent-runtime/internal/activities/token.rs`
- [X] T096 Define the broker token API in TypeSpec (`POST /internal/v1/run-tokens`, `DELETE /internal/v1/run-tokens/{runId}`, per contracts/internal-contracts.md §3) in `services/credential-broker/api/v1/main.tsp` with the emitted `openapi.yaml`; add it to the TypeSpec drift and lint check in `.github/workflows/ci.yml`; generate the agent-runtime broker client with progenitor and replace the reqwest client in `services/agent-runtime/internal/activities/token.rs` (Principle V); done when the `token_activities` tests pass unchanged and the broker contract tests pass against the spec
- [X] T040 [P] Write the agent-runtime ServiceAccount, Role, and RoleBinding (create, get, delete pods; create, delete Secrets; read `pods/log`; sandbox namespace only) in `services/agent-runtime/deploy/base/rbac.yaml`
- [X] T041 [P] Write sandbox pod spec tests (pod name `run-<runId>`, runtime class and limits from configuration, non-root, read-only root, `automountServiceAccountToken: false`, egress label for the broker policy) and an RBAC check (`kubectl auth can-i`: the agent-runtime ServiceAccount can manage only pods, Secrets, and `pods/log` in the sandbox namespace) in `services/agent-runtime/tests/integration/sandbox_pod.rs`
- [X] T042 Implement the sandbox adapter (pod `run-<runId>`, runtime class, limits, non-root, read-only root, no service account token, all from configuration; env `RUN_PROMPT` as a literal from the request, run token via `secretKeyRef`, no prompt Secret or volume) in `services/agent-runtime/internal/sandbox/pod.rs`
- [X] T043 Implement the worker entry point (task queue from configuration) in `services/agent-runtime/cmd/worker/main.rs`; add Kustomize base and overlays in `services/agent-runtime/deploy/`
- [X] T097 Add telemetry export: record the collector and backend choice in `specs/001-tracer-bullet/research.md` (R15); deploy a pinned OpenTelemetry Collector in namespace `platform` via `deploy/environments/` (base and overlays); add network-policy egress from `agents` to the collector OTLP port and matching ingress in `platform`; replace the placeholder `TELEMETRY_OTLP_ENDPOINT` in the credential-broker and agent-runtime overlays; done when the overlays render, kubeconform passes, and `check-pins.sh` covers the collector pin
- [X] T098 Add OTLP log and metric export to `libs/telemetry` with the same redaction as traces, publish a new library tag, and move the services to the new tag per FR-016 and Constitution VII; done when the library tests cover the redaction of log and metric attributes and the services build against the new tag

**Checkpoint**: platform up, credential path proven, a run can execute in a sandbox from a test.

---

## Phase 3: User Story 1 — Start a run and see the answer live in the UI (Priority: P1) 🎯 MVP

**Goal**: start a run in the UI and watch the answer stream to `completed`.

**Independent Test**: quickstart scenarios 1, 2, 10, 11, and 12.

### Tests for User Story 1

- [X] T044 [P] [US1] Contract tests for `POST /v1/runs` (201; 400 for empty prompt per data-model.md Run.prompt; 429 above the maximum per FR-007b), `GET /v1/runs/{id}`, `GET /v1/runs/{id}/output`, and the SSE `events` stream in `services/control-api/tests/contract/runs_api.rs`
- [X] T045 [P] [US1] Contract tests for the ingest API (duplicate `seq` ignored per data-model.md OutputChunk.seq; 409 after a final state; final state written once per data-model.md Run.state, Run.ended_at) in `services/control-api/tests/contract/ingest_api.rs`
- [X] T046 [P] [US1] Activity test for `executeInSandbox` (forwards chunks in order, reports `completed`; on provider rate-limit waits and retries within configured limits, then completes or fails with a readable reason; if the sandbox cannot start, reports `failed` with a readable reason) in `services/agent-runtime/tests/integration/execute_in_sandbox.rs`
- [X] T047 [P] [US1] UI tests (start form rejects empty prompt; run view appends streamed chunks; shows final state) in `apps/ui/tests/run.test.ts`
- [X] T048 [P] [US1] Browser test (Playwright) for quickstart scenario 1: start a run in the UI, see text in parts, then `completed`, against the mock model, in `apps/ui/tests/e2e/start_stream.spec.ts`

### Implementation for User Story 1

- [X] T049 [P] [US1] Write the run and chunk queries (insert run, get run, count running, append chunks idempotently, read chunks after seq, set final state once) in `services/control-api/queries/runs/*.sql` and `services/control-api/queries/chunks/*.sql`
- [X] T050 [US1] Implement the run store with `query_file!`, setting `app.owner_id` per transaction (data-model.md Run.owner_id, OutputChunk.owner_id) in `services/control-api/internal/store/`
- [X] T051 [US1] Implement `POST /v1/runs` (validate data-model.md Run.prompt; enforce the configured maximum of running runs; create Run with id per data-model.md Run.id; start `RunWorkflow` with `ownerId`) in `services/control-api/internal/http/runs.rs`
- [X] T052 [US1] Implement `GET /v1/runs/{id}`, `GET /v1/runs/{id}/output`, and the SSE `events` endpoint (chunk and state events; ends after the final state; PostgreSQL LISTEN/NOTIFY for live fan-out) in `services/control-api/internal/http/runs_read.rs`
- [X] T053 [US1] Implement the ingest endpoints with service authentication and `X-Owner-Id` in `services/control-api/internal/http/ingest.rs`
- [X] T054 [US1] Implement `executeInSandbox` (create the pod only, never a prompt Secret; follow the log stream, batch-forward chunks, heartbeat data-model.md Run.last_seq) and `reportState` in `services/agent-runtime/internal/activities/sandbox.rs`
- [X] T055 [US1] Implement the control-api entry point, Kustomize base and overlays in `services/control-api/cmd/control-api/main.rs` and `services/control-api/deploy/` Also implement the `migrate` argument for the T026 Job: apply the embedded `migrations/` with `sqlx::migrate!` using `DATABASE_URL` (migration login from Secret `<svc>-db-migrate`), then exit 0; the service itself connects only with the `<db>_app` login from Secret `<svc>-db-app` (research R10 "Logins").
- [X] T056 [P] [US1] Implement the UI start form and run view (live stream via EventSource; readable failure reason per data-model.md Run.failure_reason) in `apps/ui/src/views/start.ts` and `apps/ui/src/views/run.ts`
- [X] T057 [P] [US1] Write the UI container (static files) and its Kustomize manifests in `apps/ui/Containerfile` and `apps/ui/deploy/`
- [X] T058 [US1] End-to-end scenarios 2, 10, 11, and 12, two concurrent runs that proceed independently, and a negative access check (API and UI unreachable from outside the allowed network, FR-017), against the mock model in `tools/e2e/us1_start_stream.sh`

**Checkpoint**: MVP — a run starts in the UI and streams to completion.

---

## Phase 4: User Story 2 — Stop a running run (Priority: P2)

**Goal**: stop a streaming run; output so far stays; state `stopped`.

**Independent Test**: quickstart scenarios 3 and 4.

### Tests for User Story 2

- [X] T059 [P] [US2] Contract tests for `POST /v1/runs/{id}/stop` (running → `stopped`; final run unchanged; idempotent) in `services/control-api/tests/contract/stop_api.rs`
- [X] T060 [P] [US2] Workflow test: `stop` signal cancels `executeInSandbox`, pod deleted, token revoked, final state `stopped`, no chunk accepted afterwards in `services/agent-runtime/tests/integration/stop.rs`; add the stop histories to the replay test (T037)
- [X] T061 [P] [US2] Browser test (Playwright) for quickstart scenario 3: start a long answer in the UI, press Stop; no new text, text so far stays, state `stopped`, in `apps/ui/tests/e2e/stop.spec.ts`

### Implementation for User Story 2

- [X] T062 [US2] Handle the `stop` signal in `RunWorkflow` (cancel the activity; report `stopped`) in `services/agent-runtime/internal/workflows/run.rs`
- [X] T063 [US2] Handle cancellation in `executeInSandbox` (delete the pod; stop forwarding) in `services/agent-runtime/internal/activities/sandbox.rs`
- [X] T064 [US2] Implement `POST /v1/runs/{id}/stop` (signal the workflow; return the current Run per data-model.md Run.state) in `services/control-api/internal/http/stop.rs`
- [X] T065 [P] [US2] Add the Stop button and the "already ended" message to `apps/ui/src/views/run.ts`
- [X] T066 [US2] End-to-end scenario 4, and stop of a streaming run from the CLI, in `tools/e2e/us2_stop.sh`

**Checkpoint**: US1 and US2 work on their own.

---

## Phase 5: User Story 3 — Same actions from the CLI (Priority: P3)

**Goal**: the CLI has the same actions as the UI; both see the same runs.

**Independent Test**: quickstart scenarios 5, 6, and 7.

### Tests for User Story 3

- [X] T067 [P] [US3] Contract tests for `GET /v1/runs` (newest first by data-model.md Run.id; cursor paging; only the session owner's runs) in `services/control-api/tests/contract/list_api.rs`
- [X] T068 [P] [US3] CLI tests (`run`, `list`, `follow`, `stop`, `get`; `--output json`; exit codes 0/1/2/3) in `apps/cli/tests/cli.rs`
- [X] T069 [P] [US3] Browser tests (Playwright) for quickstart scenarios 6 and 7: start a run with the CLI, open it from the UI list (same output and state); start a run with the CLI, stop it in the UI (both show `stopped`, CLI exits 2), in `apps/ui/tests/e2e/cross_client.spec.ts`

### Implementation for User Story 3

- [X] T070 [US3] Write the list query in `services/control-api/queries/runs/list_newest.sql` and implement `GET /v1/runs` in `services/control-api/internal/http/runs_list.rs`
- [X] T071 [US3] Implement the CLI commands with the generated client (API base URL only from configuration) in `apps/cli/src/main.rs`
- [X] T072 [P] [US3] Add the run list view to `apps/ui/src/views/list.ts`
- [X] T073 [US3] End-to-end scenario 5 in `tools/e2e/us3_cli.sh`

**Checkpoint**: UI and CLI parity proven.

---

## Phase 6: User Story 4 — A run survives a framework failure (Priority: P4)

**Goal**: a worker restart or client reconnect loses no output and repeats none.

**Independent Test**: quickstart scenarios 8 and 9.

### Tests for User Story 4

- [X] T074 [P] [US4] Integration test: restart the worker mid-run; the retried activity reattaches to pod `run-<runId>` from the heartbeat `lastSeq`; no lost or duplicate chunk in `services/agent-runtime/tests/integration/worker_restart.rs`
- [X] T075 [P] [US4] SSE reconnect test with `Last-Event-ID` in `services/control-api/tests/contract/events_reconnect.rs`
- [X] T076 [P] [US4] Browser test (Playwright) for quickstart scenario 9: reload the UI during a run; text so far and live text continue, in `apps/ui/tests/e2e/reconnect.spec.ts`

### Implementation for User Story 4

- [X] T077 [US4] Implement reattach-from-heartbeat in `services/agent-runtime/internal/activities/sandbox.rs`
- [X] T078 [US4] Implement `Last-Event-ID` resume in `services/control-api/internal/http/runs_read.rs`
- [X] T079 [P] [US4] Reconnect handling in `apps/ui/src/views/run.ts`
- [X] T080 [US4] End-to-end scenario 8 in `tools/e2e/us4_durability.sh`

**Checkpoint**: all stories work on their own.

---

## Phase 7: Polish & Cross-Cutting Concerns

- [X] T081 [P] Build the eval harness (idle CPU and memory per service, memory per run with microVM, time to first output, stop latency) in `tools/evals/`
- [X] T082 Run the evals; apply the rubric; record budgets in each `service.yaml`; add the CI regression gate in `.github/workflows/ci.yml`
- [X] T083 [P] Verify telemetry: each log, metric, and trace carries the run ID and contains no secret; add the check to `tools/e2e/telemetry_check.sh`
- [X] T084 Deploy to test (`k3s-ci`) through ArgoCD with the same image digests; run all `tools/e2e/` scenarios there (SC-007)
- [X] T085 [P] Update the OKF bundle with `/okf-generate`: arc42 sections 5 (building blocks) and 6 (runtime: start, stream, stop, restart) from this plan, in `knowledge/architecture/`
- [X] T086 [P] Fill the AGENTS.md TODO sections (overview, setup, build/test/run, structure) in `AGENTS.md`
- [X] T087 Run `specs/001-tracer-bullet/quickstart.md` end to end in dev and record the result

---

## Dependencies & Execution Order

### Phase dependencies

- Setup (Phase 1) → Foundational (Phase 2) → User stories (Phases 3–6) → Polish (Phase 7)
- T009 and T010 run first in Phase 2; their results can change T011 and T032.

### User story dependencies

- **US1 (P1)**: after Phase 2. No dependency on other stories.
- **US2 (P2)**: after Phase 2; uses the run view of US1 for the button (T065 after T056).
- **US3 (P3)**: after Phase 2; the UI list view (T072) after T056.
- **US4 (P4)**: after US1 (it hardens the US1 stream path).

### Within each story

- Tests first, and failing → queries → store → endpoints/activities → UI → end-to-end script.

## Parallel Example: User Story 1

```text
T044–T048                # all tests together
T049                     # queries
T056, T057               # UI and its container, while T050–T055 proceed
```

## Implementation Strategy

### MVP first

1. Phase 1 and Phase 2 (risk spikes first).
2. Phase 3 (US1). **Stop and validate** with quickstart scenarios 1, 2, 10, 11, and 12.
3. Demo in dev.

### Incremental delivery

- US2 (stop) → US3 (CLI, list) → US4 (durability) → Polish (budgets, test deploy, docs).
- Each story is a commit set that passes its own end-to-end script.

## Phase 8: Convergence

- [X] T088 Generate and commit `Cargo.lock` in `services/control-api`, `services/agent-runtime`, `services/credential-broker`, `libs/telemetry`, and `apps/cli` once a Rust toolchain is available; run `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo build` in each to confirm the skeletons compile per T001/T002 (partial)
- [X] T089 Pin an exact Rust version (e.g. `channel = "1.xx.y"`) in each `rust-toolchain.toml` instead of `stable` per T001 (partial)
- [X] T090 [P] Make `npm test` pass with zero test files (e.g. `vitest run --passWithNoTests`) in `apps/ui/package.json` and `services/agent-runtime/runner/package.json`, so the `node` CI job in `.github/workflows/ci.yml` is not red per T008 (partial)
- [X] T091 [P] Set the real `owner` in `services/control-api/service.yaml`, `services/agent-runtime/service.yaml`, and `services/credential-broker/service.yaml` (value from the user; now `TODO(owner)`) per T003 (partial)
- [X] T092 Replace ESLint with Oxlint 1.97 + oxlint-tsgolint 7.0 (type-aware rules on typescript-go, TypeScript 7) in `apps/ui/.oxlintrc.json` and `services/agent-runtime/runner/.oxlintrc.json`; `npm run lint` runs `tsc --noEmit`, `oxlint --type-aware --deny-warnings`, and Prettier

## Phase 9: Convergence

- [X] T093 Write a multi-stage `Containerfile` (build with the pinned Rust toolchain; run as non-root on a minimal base) in `services/control-api/Containerfile`, `services/agent-runtime/Containerfile`, and `services/credential-broker/Containerfile`; the CI image job in `.github/workflows/ci.yml` builds these files and fails on each push to `main` without them per T008, plan: Project Structure (partial)
- [X] T094 Add the runner image (`services/agent-runtime/runner/Containerfile`, T035) and the UI image (`apps/ui/Containerfile`, T057) to the image matrix in `.github/workflows/ci.yml`, so CI builds each image once and tags it by digest for promotion per T008, SC-007 (partial)

## Phase 10: Convergence

- [X] T099 Emit at least one metric from each deployed service (`services/credential-broker`, `services/agent-runtime`) through `telemetry::meter`; done when a test with an in-memory exporter sees each metric per FR-016 and Constitution VII (missing)

## Phase 11: Convergence

- [X] T100 Wire the start form and run view into the app: add `apps/ui/index.html`; in `apps/ui/src/main.ts` mount `mountStartView`, switch to `mountRunView` on `onStarted`, and put the run id in the URL (e.g. `#/runs/{id}`) so a reload reopens the run; take the API base URL at runtime (same origin or a runtime config file), not at build time; done when `npm run build` emits the static files and `tests/e2e/start_stream.spec.ts` can open `/` per US1/AC1, US1/AC2, FR-001, FR-015 (missing)
- [X] T101 Show a readable message in the run view's `role="alert"` when the event stream closes without a final `state` event (EventSource `error` with `readyState` CLOSED, e.g. 404); add a test in `apps/ui/tests/run.test.ts` per FR-003, FR-007 (partial)

## Phase 12: Convergence

- [X] T102 CRITICAL: Add unit tests for `apps/ui/src/main.ts` in `apps/ui/tests/main.test.ts`: `loadBaseUrl` (uses `apiBaseUrl`, trims a trailing slash; falls back to the origin if `/config.json` is missing, not JSON, or has no `apiBaseUrl`), `routeRunId` (`#/` → none, `#/runs/{id}` → decoded id), and `start` (start view at `#/`; run view after `onStarted` and after a reload on `#/runs/{id}`; the previous run view is disposed on `hashchange`) per Constitution VII, US1/AC1, FR-015 (missing)

## Phase 13: Convergence

- [X] T103 Let the dev UI call control-api across origins: in dev the UI is port-forwarded on `http://localhost:8081` and control-api on `http://localhost:8080` (`deploy/environments/dev/network/access.yaml`), and control-api sends no CORS headers, so the browser blocks `POST /v1/runs`, `GET /v1/runs/{id}`, and the SSE `events` stream; add an allow-list of origins from configuration (e.g. `CONTROL_API_CORS_ALLOWED_ORIGINS`; empty by default → no CORS headers) to `services/control-api/internal/http/`, set it to `http://localhost:8081` only in `services/control-api/deploy/overlays/dev/`, and add a contract test (allowed origin → `Access-Control-Allow-Origin`; other origin → none; `/internal/v1` → never) per US1/AC1, FR-015, FR-017 (missing)
- [X] T104 Fix the comment in `apps/ui/deploy/overlays/dev/kustomization.yaml`: it says "Empty apiBaseUrl: the UI calls its own origin" above `{"apiBaseUrl":"http://localhost:8080"}`; state that the dev UI (port-forward 8081) calls control-api on its port-forward 8080 per T057 (partial)

## Phase 14: Convergence

- [X] T105 CRITICAL: Make the mock model deployable so `tools/e2e/us1_start_stream.sh` runs without live model calls: add Kustomize manifests (Deployment and ClusterIP Service `mock-model` on 8089, non-root, read-only root filesystem) in `tools/e2e/mock-model/deploy/`; add `mock-model` (`tools/e2e/mock-model`) to the image matrix in `.github/workflows/ci.yml`; point `BROKER_UPSTREAM_BASE_URL` at `http://mock-model.agents.svc.cluster.local:8089` in the dev overlay `services/credential-broker/deploy/overlays/dev/` (live model only by explicit opt-in); allow credential-broker egress to `mock-model` on 8089 and mock-model ingress from credential-broker only, in a test-only policy that dev and test apply and prod does not (`deploy/environments/base/network/network-policies.yaml` allows only 443 to public addresses); done when the script passes once in dev per Constitution VII, T058, quickstart scenarios 2, 10, 11, 12 (missing)
- [X] T106 Align `specs/001-tracer-bullet/quickstart.md` §3 with `tools/e2e/us1_start_stream.sh`: §3 says `tools/e2e/` drives scenarios through the CLI, but the US1 script uses the HTTP API (the CLI arrives in US3); state that US1 uses the HTTP API and that US3 tasks add the CLI path per T058 (contradicts)

## Phase 15: Convergence

- [X] T107 Run `tools/e2e/us1_start_stream.sh` once against the dev stack and record the result: add "apply `tools/e2e/mock-model/deploy` (dev and test only)" to quickstart §1 step 3 and `deploy/environments/dev/README.md`; build the mock-model image and set its pin in `tools/e2e/mock-model/deploy/kustomization.yaml`; deploy the services, the mock model, and the dev network policies; fix the script where the first run fails; done when the script exits 0 in dev (T105 done-when is still unmet) per T058, T105, quickstart scenarios 2, 10, 11, 12 (partial)
- [X] T108 Correct the story ownership in `specs/001-tracer-bullet/quickstart.md` §3: scenario 4 belongs to US2, scenario 5 to US3, and scenario 8 to US4 (`tools/e2e/us4_durability.sh`, T080), not all to "US3 tasks"; drop the misleading "(T058)" reference per T106 (contradicts)

## Phase 16: Convergence

- [X] T109 Make the FR-017 negative access checks in `tools/e2e/us1_start_stream.sh` fail closed: (a) the outside probe pod passes only on a connect timeout (curl exit 28) after the pod ran, and a positive control from the same pod and image (e.g. resolve the service name through DNS, or reach an allowed target) proves the probe works; an image pull error, a pod start error, or a DNS failure fails the check; (b) the Ingress/IngressRoute check queries each kind separately, treats a missing CRD as zero routes for that kind only, and fails on any other `kubectl` error, instead of `|| echo 0` over the whole query; done when the script still exits 0 in dev and a deliberately broken probe image makes the check fail per FR-017, T058 (partial)
- [X] T110 Replace the RFC 2119 keyword "MUST" with plain imperative text in the new "Services and mock model" section of `deploy/environments/dev/README.md` (`AGENTS.md` Voice and style: RFC 2119 keywords only in the constitution and specs) per T107 (contradicts)

## Phase 17: Convergence

- [X] T111 CRITICAL: Emit run-correlated traces and metrics from every service: wrap the control-api handlers (`POST /v1/runs`, `GET /v1/runs/{id}`, `/output`, `/events`, ingest), the agent-runtime activities, and each credential-broker proxy request in `telemetry::run_span(run_id)` (now unused, so traces carry no run ID); add at least one control-api metric (e.g. runs started, starts rejected by the limit) through `telemetry::meter`; test with an in-memory exporter that the spans carry `run_id` and the metric is emitted, in `services/control-api/internal/http/`, `services/agent-runtime/internal/activities/`, `services/credential-broker/internal/proxy/` per Constitution VII, FR-016 (partial)
- [X] T112 CRITICAL: Implement the cluster layer of `services/credential-broker/tests/security/credential_probe.rs` (every step is `todo!` although its owning tasks are done): set the canary as the broker credential, start a probe-mode run through control-api (add a runner-mode configuration value to the sandbox pod spec, unset in prod, or build the pod with `build_pod`), assert blocked direct egress and a Kata runtime class, and search run output, sandbox and service pod logs, workflow history (`temporal workflow show`), and collector spans (R15) for the canary; done when the test passes with `PROBE_CLUSTER_CONTEXT` set in dev per Constitution I, FR-013, SC-005, quickstart scenario 11 (partial)
- [X] T113 Make scenario 11 in `tools/e2e/us1_start_stream.sh` complete: search the logs of the sandbox pods (`agents-sandbox`) and the workflow history of each run created by the script for the canary, and run the T112 cluster probe by default in dev and test (fail, not skip, if it cannot run) per FR-012, SC-005, quickstart scenario 11 (partial)
- [X] T114 Delete the sandbox pod `run-<runId>` when the run ends `completed` or `failed` (today only cancel is planned to delete it, T063), after the last runner line is forwarded, idempotent on NotFound; add a test in `services/agent-runtime/tests/integration/execute_in_sandbox.rs` and an e2e check that no `run-<id>` pod remains after a final state, in `services/agent-runtime/internal/activities/sandbox.rs` per plan: Constitution Check VI ("pod deleted when run ends"), Constitution VI, SC-008 (partial)
- [X] T115 Run the Playwright test `apps/ui/tests/e2e/start_stream.spec.ts` (T048) against the dev stack (UI on its port-forward, cross-origin calls to control-api per T103) and record the result next to the US1 reference result in `deploy/environments/dev/README.md`; fix the UI or the stack where it fails per US1/AC1, US1/AC2, SC-002, SC-004, quickstart scenario 1 (partial)
- [X] T116 Add a run with a prompt of the configured maximum length (`CONTROL_API_MAX_PROMPT_CHARS`) to `tools/e2e/us1_start_stream.sh`: the sandbox pod starts with the prompt in `RUN_PROMPT` and the run reaches `completed` per plan: research R14 (mitigation "test one maximum-length run on the dev cluster"), data-model.md Run.prompt (missing)
- [X] T117 Make user-facing failure reasons free of internal names: `services/agent-runtime/internal/workflows/run.rs` prefixes each reason with the activity name (e.g. "executeInSandbox failed: …"); map each activity to readable text (e.g. "The sandbox could not start: …", "The model call failed: …"); update the unit test and the replay histories if the result changes per spec Edge cases ("readable reason"), Run.failure_reason (partial)

## Phase 18: Convergence

- [X] T118 Delete the sandbox pod on every run end, including paths that `executeInSandbox` cannot see: today it deletes `run-<runId>` only after `Ok` or a fatal error, so the pod stays (and may keep its Kata VM running) when retries end on a retryable error, on a heartbeat timeout, or on the 30 min start-to-close timeout; add an idempotent activity (e.g. `deleteSandboxPod(runId)`, NotFound = success) that `RunWorkflow` calls once after `executeInSandbox` whatever its outcome, before `revokeRunToken`, behind a workflow patch marker so running workflows still replay; add a workflow test and a replay history; record the activity and "pod deleted when the run ends" in `services/agent-runtime/api/v1/README.md` §1, and fix the stale "Not here: … pod deletion" note in `services/agent-runtime/internal/activities/sandbox.rs` per plan: Constitution Check VI, Constitution VI, Constitution II, SC-008, T114 (partial)
- [X] T119 Add a positive control to the trace search of `cluster_probe_finds_no_credential` in `services/credential-broker/tests/security/credential_probe.rs`: before counting canary hits in the collector output, assert that it holds at least one span with the probe run's `run_id` (wait for the export batch), and fail if not, so an empty or restarted collector cannot pass the check per SC-005, FR-013, FR-016, T112 (partial)

## Phase 19: Convergence

- [X] T120 Keep the final state from being lost when control-api is down: `reportState` in `services/agent-runtime/internal/workflows/run.rs` gives up after 5 attempts (about 8 s) and the workflow ignores the failure, so the run stays `running` in control-api for good and holds a slot of the run limit; retry `reportState` until it succeeds (backoff capped, e.g. 1 min; no maximum attempts); update the retry text in `services/agent-runtime/api/v1/README.md` §1; add a workflow test where the ingest state call fails longer than 8 s and then succeeds, and a replay history per SC-001, FR-007b, Constitution II (partial)
- [X] T121 Close the gap between storing a run and starting its workflow in `services/control-api/internal/http/runs.rs`: if control-api stops after the insert and before `RunWorkflow` starts, the run stays `running` for good and holds a slot of the run limit; at startup (and then at an interval from configuration) find `running` runs older than a configured age with no workflow `run-<runId>`, and start the workflow (idempotent ID) or end the run `failed` with a readable reason; add an integration test in `services/control-api/tests/integration/workflow_starter.rs` per SC-001, FR-007b (partial)
- [X] T122 [P] Add a "Start a new run" link to `#/` in the run view `apps/ui/src/views/run.ts`: failure and limit messages tell the user to start a new run, but the run view offers no way back to the start form; add a test in `apps/ui/tests/run.test.ts` per US1/AC1, FR-001 (partial)

## Phase 20: Convergence

- [X] T123 After T071, stop the streaming run in `tools/e2e/us2_stop.sh` with the CLI (`cli stop <id>`; a `cli follow <id>` of the same run exits 2 and prints no text after the stop) instead of `curl`; keep the `curl` checks only for the HTTP details; run the script in dev and record the result in `deploy/environments/dev/README.md` per T066, FR-004, FR-008, US2/AC1 (partial)
- [X] T124 Treat ingest `409` ("the run has already ended") during `executeInSandbox` as the end of forwarding, not as a fatal failure: today control-api stores `stopped` before the cancel reaches the activity (heartbeat answer, up to 1 s), so the next chunk batch gets `409` and each normal stop ends the activity failed with an error log; return a distinct end (e.g. `ExecuteEnd::RunEnded`), delete the pod, and log at info; in `RunWorkflow`, prefer `stopped` when `stop_requested` is set at the time `executeInSandbox` resolves, so a stop and a `409` in one workflow task never give `failed`; add a test in `services/agent-runtime/tests/integration/execute_in_sandbox.rs` and in `services/agent-runtime/tests/integration/stop.rs`, and a replay history, in `services/agent-runtime/internal/activities/sandbox.rs` and `services/agent-runtime/internal/workflows/run.rs` per FR-005, FR-006, FR-016, Constitution II (partial)
- [X] T125 Make the `RunWorkflow` result and `state` query match the state stored in control-api: a stop after `executeInSandbox` ended but before `reportState` stores `stopped` in control-api while the workflow ends `completed`; let `reportState` return the stored final state (ingest answer) and set the outcome from it, or record in `services/agent-runtime/api/v1/README.md` §1 and `services/control-api/api/v1/internal.md` that control-api holds the final state; add a workflow test per FR-006, contracts/internal-contracts.md §1, T062 (partial)
- [X] T126 [P] Declare the `500` Problem answer of `POST /v1/runs/{id}/stop` ("could not be stopped; try again") in `services/control-api/api/v1/main.tsp`, regenerate `openapi.yaml` and the UI and CLI clients, and check it with `assert_response_matches_spec` in `services/control-api/tests/contract/stop_api.rs` per Constitution IX (published contracts), Constitution V, T064 (partial)
- [X] T127 [P] Resolve the unused `telemetry` dependency in `apps/cli/Cargo.toml`: no code in `apps/cli/src` uses it, and each `cargo build` warns "unused dependency `telemetry`" (since T001; seen in the T071, T073 and T123 runs); FR-016 says "each component" emits logs, metrics and traces, and plan.md (Constitution IX row) says each component uses `libs/telemetry`, but the UI, the other client, emits none; decide one: (a, recommended) FR-016 covers the services and the sandbox runner, not the clients: remove the dependency, refresh `apps/cli/Cargo.lock`, and state the scope in FR-016 and the plan row; or (b) the CLI emits telemetry: init `libs/telemetry` in `apps/cli/src/main.rs` with a span per command that carries the run ID (`telemetry::run_span`), export only if an OTLP endpoint is configured, and pass error text through `telemetry::redact`; done when `task cli:ci` passes with no warning per FR-016, Constitution VII, IX, T071 (partial)
- [X] T128 [P] Find the cause of pods left in state `Completed` by a Deployment in the dev namespace `agents` (e.g. `control-api-5777d5f544-z5pj9`, seen 2026-12-09 during T073; the next deploy replaced it, so it is gone now): a Deployment pod normally restarts, so `Completed` points to a k3s or WSL restart (`wsl.exe --terminate k3s-dev`) or to a container that exits 0 on its own; after the next restart, check `kubectl get events -n agents` and the container exit code and reason; if a node restart is the cause: add a note and the cleanup command (`kubectl delete pod -n agents --field-selector=status.phase==Succeeded`) to `deploy/environments/dev/README.md`; if a service exits 0 without SIGTERM: add a task to fix that service; keep such pods in the log scans of `tools/e2e/us1_start_stream.sh`, because their logs can hold the canary, per FR-013, T066 (partial)
- [X] T129 [P] Stop the `kubectl port-forward` processes that `tools/e2e/us1_start_stream.sh`, `us2_stop.sh` and `us3_cli.sh` leave running after exit (7 left after one run of the three, seen 2026-12-09 during the T124/T125 dev check): each script calls `forward()` in a command substitution (`api="$(forward control-api …)"`), so `pids+=("$!")` runs in a subshell and `cleanup()` never sees the PID; write the PID to a file in `$tmp` (or set the URL through a variable, not `$(…)`) and kill those PIDs in `cleanup()`; add a check at the end of each script that no `port-forward` child of the script is still running; run the three scripts in dev and confirm with `pgrep -f 'kubectl.*port-forward'` that none is left per T066, T073 (partial)

## Phase 21: Convergence

- [X] T130 Tell the CLI user that a run already ended: if `cli stop <id>` gets a `completed` or `failed` run, print "The run already ended. Its state does not change." on stderr (the UI text in `apps/ui/src/views/run.ts`), keep stdout and the exit code as they are; assert the message in `apps/cli/tests/cli.rs` (today only exit 0 and the JSON body) and in `tools/e2e/us3_cli.sh` (today only `completed`), in `apps/cli/src/main.rs` `stop()` per US2/AC2, SC-004, FR-008 (partial)
- [X] T131 Prove the empty-prompt scenario from the CLI: add `cli run ""` and `cli run "   "` cases (exit 1, stderr shows the API detail "The prompt is empty. Enter a prompt.", no run created) to `apps/cli/tests/cli.rs` (400 Problem mock) and `tools/e2e/us3_cli.sh` (live API); today only a missing argument and a `429` are tested, per US1/AC3, FR-002, SC-004, T068 (partial)
- [X] T132 [P] Add a Playwright test for the UI → CLI direction of quickstart scenario 6: start a run in the UI form, then `cli follow <id> --output json` shows the same text and final state as the UI; `apps/ui/tests/e2e/cross_client.spec.ts` covers only CLI start → UI open, and `tools/e2e/us3_cli.sh` starts its "UI" run with `curl`, per US3/AC2, FR-008, T069 (partial)
- [X] T133 [P] Let the UI open a run by its identifier: add a run-ID field to `apps/ui/src/views/list.ts` that goes to `#/runs/{id}` (an unknown ID shows the existing not-found message), with tests in `apps/ui/tests/list.test.ts`; today only a hand-edited URL hash does this, while the CLI has `get`/`follow <id>`, per FR-007a, spec Clarifications (run ID), FR-008 (partial)
- [X] T134 [P] Declare the `500` Problem answer on every public operation that returns one (`Runs.list` when the store fails in `services/control-api/internal/http/runs_list.rs`; check `start`, `get`, `output` and `events` the same way) in `services/control-api/api/v1/main.tsp` and `specs/001-tracer-bullet/contracts/control-api-v1.tsp`, regenerate `openapi.yaml` and the UI and CLI clients, and check each with `assert_response_matches_spec`, as T126 did for stop, per Constitution IX, T126 (partial)
- [X] T135 [P] Remove stale text: `services/control-api/internal/http/runs_list.rs` header says "The contract declares only `200`" (it declares `400` since T126); `tools/e2e/us1_start_stream.sh` says "No list endpoint yet (US3)"; `specs/001-tracer-bullet/quickstart.md` §3 says "The CLI does not exist yet"; state instead that US1 keeps the HTTP API on purpose and US2/US3 use the CLI, per plan: Testing (CLI-driven e2e), T070, T106, T108 (contradicts)
- [X] T136 [P] Make the dev run records reproducible: re-record the US1/US2/US3 and Playwright reference results in `deploy/environments/dev/README.md` against a commit (today "HEAD `010f7dc` plus the Phase 20 working tree"), include the T129 check (no `kubectl port-forward` left), write the test and spec-file counts (e.g. "5 tests in 3 spec files", after T132) instead of "all 4 specs", and set the `E2E_UI_URL` example in `apps/ui/playwright.config.ts` to `http://localhost:8081` (the README port), per T069, T073, T129 (partial)
- [X] T137 [P] Declare the `400` Problem answer of `GET /v1/runs/{id}/output` (`afterSeq` not a whole number; returned today by `services/control-api/internal/http/runs_read.rs` but not in the contract) in `services/control-api/api/v1/main.tsp` and `specs/001-tracer-bullet/contracts/control-api-v1.tsp`, regenerate `openapi.yaml` and the UI client, and check it with `assert_response_matches_spec` in `services/control-api/tests/contract/runs_api.rs`, as T126 and T134 did, per Constitution IX, T134 (partial)

## Phase 22: Convergence

- [X] T138 Retry the event stream after a declared `500`: since T134 the generated CLI client maps a `500` of `GET /v1/runs/{id}/events` to `Error::ErrorResponse`, and `retryable()` in `apps/cli/src/main.rs` retries only `UnexpectedResponse` with a 5xx, so `cli follow` and `cli run` exit 1 instead of reconnecting with `Last-Event-ID` (its comment still says "a server error may pass"); treat an `ErrorResponse` with a 5xx status as retryable, keep `404` final, and add a case to `apps/cli/tests/cli.rs` where a reconnect gets `500` once and then the run completes with each chunk printed once, per FR-007 (after a reconnect), US3/AC1, T134 (partial)
- [X] T139 Make `apps/cli` build on its own: `apps/cli/build.rs` reads `../../services/control-api/api/v1/openapi.yaml` at build time, so the CLI does not build outside this repository; do as the UI does (`apps/ui/src/api/gen/` is committed and checked by `check-gen-api`): commit the generated client in `apps/cli/src/`, add a `gen-api` and a `check-gen-api` task to `apps/cli/Taskfile.yml`, run the check in `task cli:ci`, and drop the build-time generation and its build dependencies, per plan: Structure Decision (the CLI is its own Cargo project, built on its own), Constitution IX (partial)
- [X] T140 [P] Make the UI answer a second Stop like the CLI: `apps/ui/src/views/run.ts` shows "The run already ended. Its state does not change." for any final state it has shown, including `stopped`, while `cli stop` of a `stopped` run prints only `stopped` (`tools/e2e/us3_cli.sh` asserts this); show the message only for `completed` or `failed`, show the current state for `stopped`, and update `apps/ui/tests/run.test.ts`, per Edge case (stop twice), FR-008, T130 (contradicts)
- [X] T141 [P] Remove the stale comment "Track every created run: GET /v1/runs (list) arrives with US3 (T070)." in `tools/e2e/us1_start_stream.sh`; state that the script tracks its own run IDs on purpose, per T135, plan: Testing (contradicts)
- [X] T142 [P] Describe both directions of quickstart scenario 6 in `specs/001-tracer-bullet/quickstart.md`: the table row says only "Start in the CLI, open it from the UI list" (FR-007a), but US3/AC2 is "started from the UI, followed from the CLI", which `apps/ui/tests/e2e/cross_client.spec.ts` tests since T132; add the UI → CLI direction and map each direction to its spec reference, per US3/AC2, T132 (contradicts)
- [X] T143 [P] Cover the declared `500` of `GET /v1/runs` in the UI list view: `apps/ui/src/views/list.ts` and `apps/ui/tests/list.test.ts` name only "a 400 Problem", and the only Problem test uses `400`; add a test for a `500` Problem (detail shown in the alert, "More runs" retry works) and name `400` and `500` in both header comments, per FR-007a, T134 (partial)

## Phase 23: Convergence

- [X] T144 After T145 and T146, re-run `tools/e2e/us1_start_stream.sh`, `us2_stop.sh`, `us3_cli.sh` and the full Playwright suite in dev from a clean checkout of the new commit, and re-record each result in `deploy/environments/dev/README.md` with that commit, the counts and the port-forward check: today every record names `aca09f4`, but the UI Stop answer (T140), the list view (T143), the CLI reconnect (T138) and the CLI build (T139) changed after it and have no live run, per T136, T073, T069, Phase 5 checkpoint (partial)
- [X] T145 Show the state `running` in CLI text mode: `run()` in `apps/cli/src/main.rs` prints only `run <id> started` on stderr, and `follow` ignores `running` state events, so a text-mode user never sees "running" (JSON mode shows it in the `run` line); print `state: running` on stderr once the run starts (and when `follow` gets a `running` state first), keep stdout for answer text only, and assert it in `apps/cli/tests/cli.rs`, per US1/AC1 from the CLI (US3 Independent Test, SC-004) (partial)
- [X] T146 Write CLI errors as JSON with `--output json`: today `main()` in `apps/cli/src/main.rs` writes each error as `error: <text>` on stderr in both formats, so a script gets only exit code 1 and free text (e.g. for an empty prompt `400`, a `429`, a `404`, a `500` or a lost connection); with `--output json`, write one JSON line on stderr, e.g. `{"type":"error","status":429,"detail":"..."}` (`status` absent for a connection error), keep the exit codes, test each case in `apps/cli/tests/cli.rs`, and state the error line in `specs/001-tracer-bullet/contracts/internal-contracts.md` §5, per FR-009, internal-contracts §5 (partial)

## Phase 24: Convergence

- [X] T147 Show the current state when `cli follow` starts: the events stream sends a `state` event only for a final state (`services/control-api/internal/http/runs_read.rs` `fill()`), and `follow()` in `apps/cli/src/main.rs` reads only the stream, so a follow of a running run shows no `running` in text mode (stderr) or JSON mode (stdout), while the UI reads `GET /v1/runs/{id}` first and shows it (`apps/ui/src/views/run.ts`); read `GET /v1/runs/{id}` before the stream, as the UI does (no contract change): text mode prints `state: running` on stderr, JSON mode prints `{"type":"state","state":"running"}` on stdout, a final run keeps today's output; replace the mocked `running` stream event in `apps/cli/tests/cli.rs` with the real server shape, and assert in the UI → CLI test of `apps/ui/tests/e2e/cross_client.spec.ts` that the CLI shows `running` while the UI shows `running`, per US3/AC2, FR-008, internal-contracts §5, T145 (partial)
- [X] T148 After T147, cover T145, T146 and T147 live in `tools/e2e/us3_cli.sh`: assert `state: running` on text-mode stderr of `cli run`; assert one JSON error line on stderr (`type`, `status`, `detail`) for `cli --output json run ""` (`400`), an unknown id (`404`) and an unreachable API (no `status`); assert that `cli follow --output json` of a running run prints a `running` state line; then re-run the three e2e scripts and the Playwright suite in dev from a clean checkout and re-record the results in `deploy/environments/dev/README.md` with that commit, per FR-009, internal-contracts §5, T144, T145, T146 (partial)
- [X] T149 After T147, define the CLI JSON line shapes in `specs/001-tracer-bullet/contracts/internal-contracts.md` §5: `{"type":"run",…Run}` (`run` only, first), `{"type":"chunk","seq":N,"text":"…"}`, `{"type":"state","state":"…","failureReason"?}`, and the JSON bodies of `list` (RunPage), `stop` (Run) and `get` (Run plus `output`); align the header comment of `apps/ui/tests/e2e/support/cli.ts`, which says "The contract does not fix the line shapes" and describes assumed shapes that differ from the `type` field, per FR-009, internal-contracts §5 (partial)
- [X] T150 Tell a reader how to set up the CLI: add a step to `specs/001-tracer-bullet/quickstart.md` §1 to build `apps/cli` and set `CONTROL_API_URL` or pass `--api-url` (the CLI exits 1 without a base URL), and rename the heading "Services and mock model (US1 end-to-end)" in `deploy/environments/dev/README.md`, which now holds the US1–US3 and Playwright records, per US3 Independent Test, quickstart scenarios 5–7, T136 (partial)

## Phase 25: Convergence

- [X] T151 [P] State every exit code `1` case and the success cases in one form: the contract line (`specs/001-tracer-bullet/contracts/internal-contracts.md` §5), the `--help` text (`after_help` in `apps/cli/src/main.rs`), the header of `apps/cli/tests/cli.rs` and of `apps/ui/tests/e2e/support/cli.ts` say "`1` usage or connection error", but the CLI also exits 1 on an API error (e.g. `400`, `404`, `429`, `500`) and on a configuration error, and exits 0 for `list` and for `get` of a running run (the `main.rs` header says this); use the `main.rs` wording in all four places, per FR-009, internal-contracts §5, T146 (partial)
- [X] T152 [P] Remove the stale "Assumptions (not fixed elsewhere)" in the header of `apps/ui/tests/e2e/cross_client.spec.ts`: since T149, contract §5 fixes the JSON line shapes (the `run` line first, then `chunk` and `state` lines; `follow` replays from the start and prints a `running` state line first); refer to contract §5 for these and keep as assumption only what the contract does not state (the CLI prints the stored text before the final state), per internal-contracts §5, T149 (contradicts)

## Phase 26: Convergence (US4 follow-up; decisions of 2026-12-10)

- [X] T153 [US4] Keep the sandbox pod on a cancel that is not a stop: SDK 1.4.0 does not tell `executeInSandbox` why it was cancelled, and `execute_or_cancel` in `services/agent-runtime/internal/activities/sandbox.rs` deletes pod `run-<runId>` on every cancel, so a worker that lost the server and comes back after its attempt timed out deletes the pod that the retry already reattached to; decision (1a): the activity never deletes the pod on a cancel; it only stops forwarding and returns `Cancelled`; `RunWorkflow` deletes the pod through `deleteSandboxPod` (T118) after `executeInSandbox` ends, also after a stop; first change the tests in `services/agent-runtime/tests/integration/execute_in_sandbox.rs` (cancel keeps the pod) and `stop.rs` (after a stop the pod is gone, deleted by the workflow), see them fail, then change the code; update the module header and `services/agent-runtime/api/v1/README.md` §1 per FR-005, FR-010, Constitution II, SC-008
- [X] T154 [US4] Stop the worker in a bounded time: on SIGTERM `services/agent-runtime/cmd/worker/main.rs` waits for running activities with no limit, so a rollout waits for each run, and a SIGKILL mid-run delays the retry by the 30 s heartbeat timeout; decision (2a): wait at most a configured period (`AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS`, 5 s in all overlays), then end each running `executeInSandbox` with a retryable failure (not a cancel, and the pod stays) so another worker retries at once and reattaches from the heartbeat; set `terminationGracePeriodSeconds` above the period plus the telemetry flush; first add a failing test (worker shutdown mid-run → attempt 2 on a second worker well before the heartbeat timeout; each seq forwarded once; one pod) next to `services/agent-runtime/tests/integration/worker_restart.rs` per FR-010, Constitution II, VIII
- [X] T155 [US4] Apply the 40 s retry limit only to retries: `services/agent-runtime/runner/src/agent-sdk.ts` aborts the whole answer after `MAX_TOTAL_MS` (40 s), so in dev each answer longer than 40 s fails "model request timed out", while contract §4 limits only the retries on `429`/`529` to 40 s; check the `messages_api` backend (`model.ts`, `REQUEST_TIMEOUT_MS` 30 s) for the same fault on a long stream; first add failing tests in `services/agent-runtime/runner/tests/runner.test.ts` with a mock answer longer than 60 s (time faked or a short configured limit) for both backends, then fix; a long answer is bounded only by the activity timeout per contracts/internal-contracts.md §4, FR-003
- [X] T156 [US4] After T153–T155, update `tools/e2e/us4_durability.sh`: use an answer longer than the heartbeat timeout so live text streams after the retry reattaches; expect the retry path (attempt 2 or later, same pod UID) for `delete` and `rollout` too; check that a stop still leaves no `run-<id>` pod; rebuild the agent-runtime and runner images, deploy to dev, re-run the four e2e scripts and the Playwright suite, and record the results in `deploy/environments/dev/README.md` per T080, quickstart scenario 8, SC-008

## Phase 27: Convergence

- [X] T157 Emit metrics for the runner events and the `executeInSandbox` outcomes: `services/agent-runtime/internal/activities/metrics.rs` instruments only `issueRunToken` and `revokeRunToken`, and `sandbox.rs` emits only logs and spans for forwarded chunks, runner `done`/`error`, reattach, cancel and `RunEnded`; add fixed-attribute counters through `telemetry::meter` and prove them with an in-memory exporter test, as T099 did, per FR-016, plan: Constitution Check VII, Constitution VII (partial)
- [X] T158 Keep worker loss from using the sandbox retry budget: `EXECUTE_MAX_ATTEMPTS = 3` in `services/agent-runtime/internal/workflows/run.rs` counts sandbox errors, heartbeat timeouts and `WorkerShutdown` failures (T154) alike, so three worker restarts or rollouts during one long run end a healthy run `failed`; give worker loss its own budget, or none (e.g. the workflow schedules `executeInSandbox` again after a `WorkerShutdown` or heartbeat-timeout failure without counting it, behind a patch marker, with a replay history); state the rule in contracts/internal-contracts.md §1 and `services/agent-runtime/api/v1/README.md` §1; add a test with 3 or more worker shutdowns in one run per Constitution II, FR-010, SC-001 (partial)
- [X] T159 Keep a stale attempt from deleting the pod of a live retry: `execute` in `services/agent-runtime/internal/activities/sandbox.rs` still deletes pod `run-<runId>` after `Done`, `RunEnded` or a fatal error in any attempt, so an attempt on a worker that lost the server (the T153 case) can reach `done` and delete the pod that the retry follows; the retry then gets `404` and ends the run `failed` with all output delivered; make pod deletion workflow-only (`deleteSandboxPod`, T118) and update the module header and contract §1; add a test with two live attempts on one run per T153, FR-010, Constitution II (partial)
- [X] T160 Take the runner limits from configuration: `services/agent-runtime/runner/src/model.ts` hard-codes `LIMITS` (5 requests, 40 s retries, 30 s request, 60 s idle) and `MAX_TOKENS = 1024`, which caps every `messages_api` answer (the run still ends `completed` with a cut answer) while `agent_sdk` sets no cap; contract §4 says "limits from configuration"; read them from runner env set by the agent-runtime sandbox pod spec and overlays, make both backends apply the same answer-token cap, document the cap in contract §4, and end a cut answer (`stop_reason` `max_tokens`) with a readable note or state per spec Edge cases, per contract §4, Constitution VIII, FR-003 (contradicts)
- [X] T161 Show the UI across a worker restart: `tools/e2e/us4_durability.sh` checks the final state only through the API and the CLI, and `apps/ui/tests/e2e/reconnect.spec.ts` covers only a reload (scenario 9); add a check where the UI run view stays open through a worker restart and shows `completed` with the full text once (e.g. a Playwright test with a restart hook command from the environment, run by the script) per US4/AC1, quickstart scenario 8 (partial)
- [X] T162 Declare the resume rules of `Runs.events` in `services/control-api/api/v1/main.tsp` and `specs/001-tracer-bullet/contracts/control-api-v1.tsp` as an operation description that reaches `openapi.yaml`: each `chunk` event has `id: <seq>`, the `state` event has no `id`, the stream can end without a `state` event (e.g. a store error; the client resumes with `Last-Event-ID`), and an id that is not a whole number replays from seq 1; regenerate `openapi.yaml` and the UI and CLI clients per Constitution IX, Constitution V, FR-007, T078 (partial)
- [X] T163 Make the US4 dev record reproducible: `deploy/environments/dev/README.md` credits the `us4_durability.sh` result (107 passed) to commit `9b89654`, but the script with the checks that produce it (`sigterm_ms`, `retry_bound`) first appears in `726ff31`; re-run the script from a clean checkout of the current commit and re-record, or credit the script to `726ff31` and the images to `9b89654`, per T136, T144, T156 (contradicts)
- [X] T164 Tie the worker shutdown grace period to the pod termination period: `services/agent-runtime/internal/config.rs` accepts `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` up to 300, but `deploy/base/deployment.yaml` fixes `terminationGracePeriodSeconds: 30` (grace 5 s + flush 15 s), so a grace above about 10 s gets SIGKILL before the hand-over; lower the bound to fit, or set both values from one overlay value, and test the bound per T154, Constitution VIII (partial)
- [X] T165 Remove stale text: "Values come from evals (T077)" in `services/control-api/service.yaml`, `services/agent-runtime/service.yaml`, `services/credential-broker/service.yaml` and "(R13 … T077)" in `services/agent-runtime/deploy/base/deployment.yaml` (the eval harness is T081/T082); "delete on cancel or end" in `services/agent-runtime/deploy/base/rbac.yaml` (since T153 only `deleteSandboxPod` deletes on a cancel); the instructions to past tasks "T038 MUST set `maximum_attempts`" and "T039+ MAY tighten it from configuration" in `services/agent-runtime/internal/workflows/run.rs` (state the current contract values) per T153, T081, T082 (contradicts)
- [X] T166 Make two tests prove their claims: in `apps/ui/tests/run.test.ts` "restores the retry budget after a reopened stream opens" emits `open` and then a chunk, and the chunk alone also restores the budget, so emit only `open`; in `services/control-api/tests/contract/events_reconnect.rs` the case list "not a whole number" holds `"0"`, so move it to its own case per T079, T075 (partial)

## Phase 28: Convergence

- [X] T167 Bound the total time of `executeInSandbox` across its retries: since T158 a start-to-close timeout (30 min) counts as a worker loss, so the retry policy allows up to 23 attempts of 30 min each (about 11.5 h); a stuck log follow keeps its heartbeat, so the sandbox pod (Kata VM) lives that long; contract §1 says "start-to-close 30 min (upper bound for one run)", and §4 says the start-to-close timeout "is the outer limit"; add a schedule-to-close timeout (e.g. 30 min) to `execute_options` in `services/agent-runtime/internal/workflows/run.rs` (behind a patch marker if replay needs one), or count a start-to-close timeout in the sandbox error budget; state the bound in `specs/001-tracer-bullet/contracts/internal-contracts.md` §1 and §4 and in `services/agent-runtime/api/v1/README.md`; first add a failing workflow test where each attempt times out and the run ends `failed` within the bound, per FR-010, SC-001, SC-008, Constitution VI (contradicts)

## Phase 29: Convergence

- [X] T168 CRITICAL: Make CI measure the budgets: the `evals` job in `.github/workflows/ci.yml` runs `task evals:ci`, which checks only the committed `tools/evals/results/dev-latest.json`, so a code change that exceeds a budget passes CI until someone re-measures by hand (`knowledge/architecture/11-risks-and-technical-debt.md` lists this as a debt); add a gate that measures the promoted build and fails on a regression, e.g. a job after promotion to test that runs `task evals:gate -- --context k3s-ci --environment test` on a runner that reaches `k3s-ci`; let `tools/evals/Taskfile.yml` write the result per environment (today `measure` always writes `dev-latest.json`) and check each environment against a baseline of the same environment (RUBRIC.md "same environment"); owner decides the runner and the trigger; update `tools/evals/README.md` and RUBRIC.md §Gate per Constitution VI, research R13, T082 (contradicts)
- [X] T169 CRITICAL: Run the same build in dev and test: test runs the CI digests of run `48531431979` (`tools/promote.sh test`), but dev runs locally built images (`localdev/*`, `deploy/environments/dev/README.md`), the dev overlays still pin `registry.invalid` placeholders, and `tools/promote.sh` accepts only `test`; let promotion (or a documented dev step) put the CI digests on `k3s-dev` (pull from `ghcr.io` with a pull Secret, or import by digest), re-run `tools/e2e/us1`–`us4`, `telemetry_check.sh` and the Playwright suite in dev with those digests, and record the same digests in the dev and test records per SC-007, FR-015, Constitution VIII ("one build artifact"), T084 (partial)
- [X] T170 Resolve the metric correlation conflict: T083 says each metric carries the run ID, but `tools/e2e/telemetry_check.sh` asserts that no metric data point carries one (draft ADR-0018, bounded series count), and FR-016 asks for metrics "that correlate to the run"; owner decides: (a) accept ADR-0018 and state in plan.md (Constitution Check VII row) that metrics correlate through exemplars or not per run, or (b) attach exemplars (trace ID) to the metric data points through `libs/telemetry` and assert them in `tools/e2e/telemetry_parse.py`; set the ADR status to match per FR-016, Constitution VII, T083 (contradicts)
- [X] T171 Roll the pods on a config-only ArgoCD sync: every `configMapGenerator` in `services/*/deploy/base/kustomization.yaml` and `apps/ui/deploy/{base,overlays/*}/kustomization.yaml` sets `disableNameSuffixHash: true`, so a changed value reaches no pod until a manual `kubectl rollout restart` (`deploy/environments/test/README.md` "Open items"); enable the name hash (or add a config checksum annotation), check that the PreSync migration Jobs still find their ConfigMaps, add an offline check (e.g. `kustomize build` shows a hashed name referenced by each Deployment), and remove the open item per FR-015, Constitution VIII, T084 (partial)
- [X] T172 Update the OKF bundle after T084 with `/okf-generate`: `knowledge/architecture/07-deployment-view.md` says "Not deployed. No ArgoCD Application exists for the services" for test, `10-quality-requirements.md` QS-9 says "Not verified", `11-risks-and-technical-debt.md` lists "Services not deployed in test and prod" and "Budgets measured only in dev", all at commit `35623a2`; record the test deployment (CI run `48531431979`, `argocd-services.yaml`, `tools/promote.sh`), the test e2e and eval results (`tools/evals/results/test-latest.json`), and the remaining debts (prod, T168, T169); done when `task knowledge` passes per T085, SC-007, spec Assumptions ("budget numbers ... recorded in the architecture bundle") (partial)
- [X] T173 [P] Align `specs/001-tracer-bullet/quickstart.md` with the test path of T084: §4 says "Push to the branch → CI builds once → ArgoCD syncs", but the flow is CI → `tools/promote.sh test <ci-run-id>` → commit and push → ArgoCD; the Prerequisites omit the one-time Secrets (`ghcr-pull`, ingest key, broker credential) and the test edges (`deploy/environments/test/README.md` "Services"); refer to that README per T084, T087, SC-007 (contradicts)
- [X] T174 [P] Check and correct the prod UI open item in `deploy/environments/test/README.md`: it says `apps/ui/deploy/overlays/prod` needs the control-api edge and CORS "as test does", but `deploy/environments/prod/network/access.yaml` routes `/v1` to control-api through Traefik on the UI host, so `apiBaseUrl: ""` fits prod; keep one statement: fix the README item, or the prod overlay and access rules if the route does not work per FR-015, FR-017, T084 (contradicts)
- [X] T175 [P] Add the test deploy path to `AGENTS.md` "Build, test, and run": promotion (`tools/promote.sh test <ci-run-id>`), ArgoCD Applications (`deploy/environments/test/argocd-services.yaml`), and the test record (`deploy/environments/test/README.md`); today it names only dev per T086, T084 (partial)

## Phase 30: Convergence

- [X] T176 CRITICAL: Audit each credential use, also when the audit insert fails: `services/credential-broker/internal/proxy/mod.rs` writes the CredentialUseRecord only after the upstream answers and only logs a failed insert (module table row "Audit insert fails after upstream answered → none"), so a use can reach the model with no record; write the record before forwarding (e.g. an `outcome` `pending` row, updated with the status at headers) and refuse with a fixed `503` body if that insert fails; first add a failing contract test (audit insert fails → no upstream call, no credential data in the body) in `services/credential-broker/tests/contract/broker_api.rs`; update the module table per Constitution I ("each use … audited"), FR-014 (partial)
- [X] T177 CRITICAL: Give the sandbox runner a CPU budget: `services/agent-runtime/service.yaml` sets `run_memory_mib` only, and `tools/evals/evals.py` and `tools/evals/RUBRIC.md` measure no CPU per running run; measure the CPU of the sandbox pod (microVM included) during a run, add `run_cpu_millicores` to the rubric table, the gate check and `service.yaml` (through `task evals:budgets`), and test the new check in `tools/evals/test_evals.py`; or record the deviation in plan.md Complexity Tracking with the reason per Constitution VI ("each component … CPU and memory budgets"), research R13 (partial)
- [X] T178 CRITICAL: Reject a subscription token in test and prod whatever the configured kind: with `BROKER_CREDENTIAL_KIND=api_key`, a credential with the `sk-ant-oat` prefix only logs a warning in `services/credential-broker/cmd/credential-broker/main.rs` (`credential_shape_ok`), and the broker forwards it; if the subscription allow flag is off: refuse to start when the credential has the subscription prefix; keep the warning for other prefix mismatches; first add a failing unit test next to `services/credential-broker/internal/config.rs` per Constitution Constraints ("test and prod … Subscription credentials MUST be rejected"), data-model.md "Delegated credential" (partial)
- [X] T179 Add the prod path for the tested build: `tools/promote.sh` refuses `prod`, the prod overlays pin `registry.invalid` placeholders (`services/*/deploy/overlays/prod/`, `apps/ui/deploy/overlays/prod/`), and `deploy/environments/prod/argocd-application.yaml` has no Applications for the services; let `tools/promote.sh prod` copy the digests only from the test overlays, and refuse unless the `evals-test` gate (`.github/workflows/evals-test.yml`) passed for that digest set; add `deploy/environments/prod/argocd-services.yaml`; state the steps in `deploy/environments/prod/README.md` and `AGENTS.md`; update `knowledge/architecture/07-deployment-view.md` and `11-risks-and-technical-debt.md` with `/okf-generate` per FR-015, Constitution Constraints ("Prod MUST run only artifacts that passed test"), Constitution VI (gate before prod) (missing)
- [X] T180 Keep open event streams from starving the request pool: each `GET /v1/runs/{id}/events` of a running run holds one connection of the `CONTROL_API_DB_POOL_SIZE` pool through `PgListener::connect_with(&self.pool)` in `services/control-api/internal/store/mod.rs` (`listen`), with no cap, so about 20 open viewers make start, stop, get and ingest time out with `500`, and ingest errors use the sandbox error budget; use one shared LISTEN connection with in-process fan-out (research R5), or a separate configured listener pool or stream cap; add a test with open streams above the pool size where start, stop and ingest still answer per FR-004, FR-007, Edge case (concurrent runs), research R5 (partial)
- [X] T181 Bound the sandbox pod life when `deleteSandboxPod` fails: `services/agent-runtime/internal/workflows/run.rs` ignores a failed `deleteSandboxPod` after its retries, and `services/agent-runtime/internal/sandbox/pod.rs` sets no `activeDeadlineSeconds`, so a short Kubernetes API outage at run end leaves the pod (Kata VM) running; set `activeDeadlineSeconds` from configuration (at least the `executeInSandbox` schedule-to-close bound), and test it in `services/agent-runtime/tests/integration/sandbox_pod.rs` per SC-008, Constitution VI ("idle agents MUST NOT hold compute") (partial)
- [X] T182 Deny unbounded disk in the sandbox: `services/agent-runtime/internal/sandbox/pod.rs` sets CPU and memory limits only, and the `/state` emptyDir has no `sizeLimit`; add an `ephemeral-storage` limit and an emptyDir `sizeLimit`, both from configuration (agent-runtime overlays), and check them in `services/agent-runtime/tests/integration/sandbox_pod.rs` per FR-011, Constitution IV ("deny … resources by default") (partial)
- [X] T183 End a `running` run whose workflow is closed: `services/control-api/internal/reconcile.rs` counts `Started::Existing` as healthy, also for a closed workflow, so a run whose `reportState` ended non-retryable (e.g. ingest `401` after a rotated ingest token, `services/agent-runtime/internal/activities/sandbox.rs` `post`) stays `running` and holds a slot of the run limit; in the reconcile pass, describe workflow `run-<runId>`; if it is closed: store its result state, or `failed` with a readable reason; add a case to `services/control-api/tests/integration/workflow_starter.rs` per SC-001, FR-007b, T121 (partial)
- [X] T184 Count the run limit per environment: `services/control-api/queries/runs/count_running.sql` counts under RLS for `app.owner_id`, and `queries/runs/lock_starts.sql` locks per owner, so the limit is per owner; count across owners (e.g. a `SECURITY DEFINER` count function and one start lock, with a migration and an access test), or record "per owner" as a decision for the sign-in feature in `knowledge/` per FR-007b ("per environment") (partial)
- [X] T185 Log the failure reason of a run: on a runner `error` line, `services/agent-runtime/internal/activities/sandbox.rs` logs "runner reported an error" without the reason, and `reportState` logs only the state, so the readable reason of a failed run is in no log or span; log the reason through `telemetry::redact` (or put it on the run span) and assert it in the span-capture test per FR-016, Constitution VII (partial)
- [X] T186 [P] Add probe mode to the runner process contract: `RUNNER_MODE=probe`, `PROBE_EGRESS_URL` and the `probe_surface`, `probe_hit`, `probe_egress` lines (`services/agent-runtime/runner/src/config.ts`, `services/agent-runtime/internal/sandbox/pod.rs`) are not in `specs/001-tracer-bullet/contracts/internal-contracts.md` §4 or `services/agent-runtime/api/v1/README.md`; state them as test-only input and output (unset in prod) per Constitution IX (published contracts), T034, T112 (partial)
- [X] T187 [P] Remove the committed Python bytecode `tools/evals/__pycache__/*.pyc` from the repository and add `__pycache__/` and `*.pyc` to `.gitignore` per Constitution IX (build outputs are not source) (unrequested)

## Phase 31: Convergence

- [X] T188 CRITICAL: Keep sandboxes away from the broker token API: `services/credential-broker/internal/lib.rs` serves `POST /internal/v1/run-tokens`, `DELETE /internal/v1/run-tokens/{runId}` and the model proxy on one listener with no caller authentication, and `deploy/environments/base/network/network-policies.yaml` (policy `credential-broker`) admits sandbox pods on that same port 8080, so code in a sandbox can mint tokens with fresh request limits, write audit records under any run ID, and revoke the token of another live run; serve the token API on its own port that only agent-runtime may reach (network policy), or require a service credential as the ingest API does (contract §2); first add a failing test (a call to the token API from the proxy port, or without the service credential, is refused); update contract §3, `services/credential-broker/api/v1/README.md`, the broker and agent-runtime overlays, per Constitution I ("each use … scoped, limited"), Constitution IV, FR-011, FR-014, contracts §3 (contradicts)
- [X] T189 Run the Phase 30 code in dev and test: the dev and test overlays still pin the digests of CI run `48531431979`, built before the Phase 30 commit, so the running images lack T176, T178, T180, T181, T182, T183 and T185, and the test overlays set sandbox deadline and disk variables that the running agent-runtime ignores; run CI on the current commit, `tools/promote.sh dev <run>` and `tools/promote.sh test <run>` with that one run, re-run `tools/e2e/us1`–`us4`, `telemetry_check.sh`, the Playwright suite and the `evals-test` gate, and re-record `deploy/environments/dev/README.md` and `deploy/environments/test/README.md` with the new digests per SC-007, FR-015, T169, T181, T182 (partial)
- [X] T190 Keep `/internal/v1` of control-api off the test edge: `deploy/environments/test/network/access.yaml` exposes control-api port 8080 on NodePort 30880 to the LAN range, and control-api serves the public and internal routes on that one listener, so any LAN host reaches the ingest endpoints (only the ingest key protects them), while the file header says `/internal/v1` "is reachable only from agent-runtime and credential-broker"; serve `/internal/v1` on a separate port with no edge (and update the base network policies and the agent-runtime ingest URL), or filter the path at the edge; add an e2e check in `tools/e2e/us1_start_stream.sh` that `/internal/v1` is not reachable through the test edge per FR-017, T013, T014, Constitution IV (contradicts)
- [X] T191 Settle the test credential: the constitution Constraints give test an Anthropic API key, but the test broker overlay `services/credential-broker/deploy/overlays/test/kustomization.yaml` sends the upstream to the mock model with a random credential (`deploy/environments/test/README.md` "Secrets"), `knowledge/architecture/07-deployment-view.md` says "Anthropic API key (test)", and research R4 says the `x-api-key` path was "not tested live", so the real provider path first runs in prod; owner decides: (a) add an opt-in live check in test (one short run through `api.anthropic.com` with the test API key, outside the default e2e path), or (b) record the deviation in plan.md Complexity Tracking and the debt table; fix the 07 row either way per Constitution Constraints (environments), Constitution VII (no live calls by default), T105 (partial)
- [X] T192 Let the runner exit on SIGTERM: `services/agent-runtime/internal/sandbox/pod.rs` says "The runner handles SIGTERM at once" and sets a 10 s grace period, but `services/agent-runtime/runner/src/` installs no signal handler and `runner/Containerfile` runs `node` as PID 1, which ignores SIGTERM, so after `deleteSandboxPod` the microVM and an open proxied model stream live up to 10 s; add a `SIGTERM` handler that aborts the model request and exits; first add a failing test in `services/agent-runtime/runner/tests/runner.test.ts` (SIGTERM during a stream → prompt exit) per SC-008, FR-005, Constitution VI (contradicts)
- [X] T193 Take the control-api timeouts from configuration: `START_TIMEOUT`, `STOP_TIMEOUT`, `DESCRIBE_TIMEOUT` (`services/control-api/internal/temporal.rs`) and `DRAIN_TIMEOUT`, `CONNECT_ATTEMPTS`, `ACQUIRE_TIMEOUT` (`services/control-api/cmd/control-api/main.rs`) are fixed in code, and `DRAIN_TIMEOUT` depends on `terminationGracePeriodSeconds: 30` in `services/control-api/deploy/base/deployment.yaml` without a check; read them from `CONTROL_API_*` variables with checked bounds, tie the drain time to the pod termination period as T164 did for agent-runtime, and test the bounds; or record the exception in plan.md Complexity Tracking per Constitution VIII, plan: Constitution Check VIII ("no … limits in code"), T164 (contradicts)
- [X] T194 Correct the stop answer after the signal: `services/control-api/internal/http/stop.rs` signals the workflow first, and if storing `stopped` then fails it answers `500` "The run could not be stopped because of an internal error. Try again.", although the workflow ends the run `stopped`; the contract (`Runs.stop` 500: the run stays running) is then false; give that path its own detail (e.g. "The stop was sent. The state may not show yet."), state both 500 cases in `services/control-api/api/v1/main.tsp` and `specs/001-tracer-bullet/contracts/control-api-v1.tsp`, regenerate `openapi.yaml` and the clients, and add a case to `services/control-api/tests/contract/stop_api.rs` per FR-004, contract `Runs.stop`, T126 (contradicts)
- [X] T195 Give `cli follow` the reconnect window of the UI: `apps/cli/src/main.rs` gives up after `MAX_RECONNECTS` 3 with a 250 ms step (about 1.5 s), while `apps/ui/src/views/run.ts` retries for about 30 s, so `cli run` and `cli follow` exit 1 during a control-api pod restart that the UI survives; use the same window (about 30 s, bounded backoff), and add a case to `apps/cli/tests/cli.rs` where reconnects fail for longer than 1.5 s and the run then completes with each chunk printed once per FR-007 ("including after a reconnect"), FR-008, T138 (partial)
- [X] T196 [P] Fix the budgets line in `AGENTS.md`: `task evals:measure -- --context <ctx>` fails without `--environment` (`tools/evals/evals.py`), and the CI gate is `task evals:gate` in `.github/workflows/evals-test.yml`, not `task evals:check` (that one only checks committed results); write the working command and name the gate per T168, T175 (contradicts)
- [X] T197 [P] Fail the image job on a missing Containerfile: `.github/workflows/ci.yml` (image matrix, step "Check for Containerfile") only logs a notice and skips the image, so `image-digests` can lack an image with no error, while T093 says the job fails without them; fail the step, and remove the stale "(runner: T035, ui: T057)" comment per T093, T094, SC-007 (contradicts)
- [X] T198 [P] Fix the stale comment in `deploy/environments/prod/network/access.yaml`: it says Service `traefik` has `externalTrafficPolicy Cluster`, but `deploy/environments/prod/cluster/traefik-config.yaml` sets `Local`; keep the open point on checking the client address after the first prod deploy per FR-017, T014 (contradicts)

## Phase 32: Convergence

- [X] T199 Make the runner test "an answer longer than every limit completes with every chunk" (`agent_sdk` backend) in `services/agent-runtime/runner/tests/runner.test.ts` stable: it failed once in CI run `48583054515` (commit `1fabedf`, same code that passed in `48578016966` and `48585036753`) with "model stream stalled … 2 s", because the injected 2 s idle limit leaves little margin on a slow runner; give the mock stream a gap that stays well below the idle limit while the total answer still exceeds every other limit (or raise the injected idle limit with the other limits), and check it with repeated runs (e.g. 20 in a row) per Constitution VII, T155, T160 (partial)
- [ ] T200 [P] Cancel superseded CI runs: `.github/workflows/ci.yml` has no `concurrency` group, so each push to `001-tracer-bullet` starts a full run while an older one still builds (two runs in parallel during T189); add `concurrency: {group: ci-${{ github.ref }}, cancel-in-progress: true}` for push and pull_request events, keep `main` runs uncancelled if their digests are promoted, and state the rule in `AGENTS.md` per Constitution VI (efficiency), T008 (partial)
- [ ] T201 [P] Skip the CI image build for commits that change only image digests: a promotion commit (`tools/promote.sh`, e.g. `1fabedf`) changes only overlay pins, yet `ci.yml` rebuilds and re-tests every image whose result is never promoted; add a `paths-ignore` (or a change-detection job) so a push that touches only `services/*/deploy/overlays/**`, `apps/ui/deploy/overlays/**` and `deploy/environments/*/agents/**` does not run the build and test jobs, while `evals-test.yml` still triggers on those paths; keep `config-rollout` and the network checks for overlay changes per T008, T094, SC-007 (partial)
