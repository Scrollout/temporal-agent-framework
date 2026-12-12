---

description: "Task list for 002-formal-verification"
---

# Tasks: Formal Verification of Framework Correctness

**Input**: Design documents from `specs/002-formal-verification/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: Included. The constitution (Principle VII) requires tests first. In this feature, the seeded defects (FR-015) are the tests of the models and proofs. Each one MUST exist, and MUST fail its check, before its property is marked `proved` or `conformance_checked`.

**Organization**: Tasks are grouped by user story (US1–US3). User Story 4 is deferred (spec Clarifications) and has no tasks. The environment levels (FR-021 to FR-023) are a cross-cutting phase after the stories.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependency on an open task)
- **[Story]**: User story from spec.md (US1–US3)
- Paths follow plan.md, "Project Structure" (ADR-0009)
- "data-model.md `Entity.field`" cites the canonical constraint; the task does not repeat it

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Tool pins, the root verification tool, and its Taskfile

- [X] T001 Pin QUINT_VERSION, APALACHE_VERSION, JDK_VERSION, KANI_VERSION, CARGO_MUTANTS_VERSION, and the `quint-connect`/`itf` crate versions in the `env` block of `.github/workflows/ci.yml`; each downloaded binary or archive gets a SHA-256 checksum; crates are pinned by each slice's `Cargo.lock`, not by a checksum here (research.md R1, R3, R4, R5, R8)
- [X] T002 Create `tools/verification/` with `Taskfile.yml` (tasks from contracts/check-cli.md as stubs that exit 3), `README.md`, `results/.gitkeep`, and add `tools/verification/results/*` to `.gitignore`; include it as `verify` in the root `Taskfile.yml`
- [X] T003 Implement `task verify:setup` in `tools/verification/setup.sh`: download each pinned tool from T001, check its SHA-256, install into a cache directory outside the checkout, and exit 3 on a mismatch (FR-016, contracts/check-cli.md)
- [X] T004 [P] Write the levels table (local, PR, weekly, dev, test, prod × check kind) as the single source in `tools/verification/README.md`, copied from plan.md "Verification levels" plus the dependency health check (FR-021)
- [X] T005 [P] Add the Python requirements for the verification tools (PyYAML, pytest) to `tools/verification/requirements.txt` and a `verify:test` task that runs `pytest tools/verification/tests`

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Coverage list, bounds, the common check runner, and the CI job. Every story needs them.

**⚠️ CRITICAL**: No user story work can begin until this phase is complete

- [X] T006 [P] Write failing tests for the coverage check in `tools/verification/tests/test_coverage.py`: a property without a check, a mutant, a level, or `code` fails; an unknown property in a check fails; a level not in the README table fails; a `CRED` property with status `not_covered` passes
- [X] T007 Implement `tools/verification/coverage.py` and `task verify:coverage` so T006 passes; validate data-model.md `Property.id`, `Property.kind`, `Property.checks`, `Property.code`, `Property.mutants`, `Property.bounds`, `Property.levels`, `Property.status` against the levels table of T004
- [X] T008 Create `tools/verification/properties.yaml` with all 19 properties of data-model.md "Properties of the first release", with data-model.md `Property.id`, `Property.statement`, `Property.kind`, `Property.source`, `Property.levels`, `Property.code`, and `Property.notes` filled in, and `Property.status` = `not_covered`; `task verify:coverage` fails on it until the stories add checks and mutants (test-first)
- [X] T009 [P] Create `tools/verification/bounds.yaml` with the profiles `pr` and `full` (data-model.md `BoundProfile.name`, `BoundProfile.runs`, `BoundProfile.run_limit`, `BoundProfile.worker_restarts`, `BoundProfile.retries_per_step`, `BoundProfile.kani_input_bytes`, `BoundProfile.conformance_traces`, `BoundProfile.time_budget`; spec FR-012a, FR-013)
- [X] T010 [P] Write failing tests for the common check runner in `tools/verification/tests/test_run_check.py`: one stdout line per check, one JSON result per check, exit codes 0/1/2/3, a timeout reported as exit 2 apart from property results, seed recorded, `not_run` with a reason
- [X] T011 Implement `tools/verification/run_check.py` so T010 passes: it wraps one tool call, enforces the budget from `bounds.yaml`, and writes `tools/verification/results/<check-id>.json` (data-model.md `Check.id`, `Check.kind` including `dependency_health`, `Check.task`, `Check.profile`, `Check.result` including status `not_run` with a reason; contracts/check-cli.md "Output", "Exit codes")
- [X] T012 [P] Implement the secret guard in `tools/verification/secret_guard.py` with tests in `tools/verification/tests/test_secret_guard.py`: fail on `rtk_` or `sk-ant-` in any result, trace, or input file; print byte inputs as escaped hex (FR-016a)
- [X] T013 Add a `verify` output to `tools/checks/ci-changes.sh` for `tools/verification/**`, `services/*/verification/**`, `services/*/tests/conformance/**`, and every `code` path in `tools/verification/properties.yaml`; add cases to `tools/checks/test-ci-changes.sh` (FR-011)
- [X] T014 Add the CI job `verify` to `.github/workflows/ci.yml`: runs when the `verify` output is true, calls `task verify:setup` then `task verify:ci`, uploads `tools/verification/results/` as artifact `verification-results-<part>` (one parallel job per part: tools, models, kani, kani-mutants, exhaustive) (30 days); make the job `image` need `verify` (FR-011, FR-023)

**Checkpoint**: `task verify:coverage` runs and fails on the empty coverage, and CI runs the `verify` job.

---

## Phase 3: User Story 1 - Prove the run lifecycle and run token protocol (Priority: P1) 🎯 MVP

**Goal**: Quint models of the run store, the run tokens and audit, and the run workflow, connected by one protocol model. Each US1 property is proved at the PR bounds, and each has a seeded defect that makes its check fail.

**Independent Test**: `task verify:model PROFILE=pr` passes on `main`; `task verify:mutants` reports each mutant killed; quickstart.md Scenario 2 prints a readable counterexample.

### Tests for User Story 1 (seeded defects first) ⚠️

> Write each mutant before its model action exists or before the property is marked proved. Each mutant MUST fail its check.

- [X] T015 [P] [US1] Write the model mutants for P-RUN-01, P-RUN-02, P-RUN-03, P-LIMIT-01, P-CHUNK-01, P-CHUNK-02 in `tools/verification/mutants/<property-id>/*.qnt` (e.g. `P-RUN-01/stop-overwrites-final.qnt`, `P-LIMIT-01/count-without-lock.qnt`), each overriding one action of the run store model
- [X] T016 [P] [US1] Write the model mutants for P-TOKEN-01, P-TOKEN-02, P-AUDIT-01, P-AUDIT-02 in `tools/verification/mutants/<property-id>/*.qnt` (e.g. `P-TOKEN-02/count-after-check.qnt`, `P-AUDIT-01/forward-before-pending.qnt`)
- [X] T017 [P] [US1] Write the model mutants for P-WF-01, P-WF-02, P-WF-03, P-REC-01 in `tools/verification/mutants/<property-id>/*.qnt` (e.g. `P-WF-01/skip-revoke-on-stop.qnt`, `P-WF-02/report-before-cancel-ack.qnt`, `P-REC-01/start-twice.qnt`)
- [X] T018 [US1] Implement `task verify:mutants` (model part) in `tools/verification/mutants.py` with tests in `tools/verification/tests/test_mutants.py`: each mutant must make its property's check fail; a surviving or non-applying mutant exits 1 (FR-015, contracts/check-cli.md)

### Implementation for User Story 1

- [X] T019 [P] [US1] Write the run store model in `services/control-api/verification/run_store.qnt`: actions start (advisory lock, count, insert), append chunks, set final state, stop, reconcile scan; invariants for P-RUN-01..03, P-LIMIT-01 (per owner), P-CHUNK-01..02; header per data-model.md "Model" (platform assumptions, scaled constants, bound profiles)
- [X] T020 [P] [US1] Write the run tokens and audit model in `services/credential-broker/verification/run_tokens.qnt`: issue (re-issue revokes in one transaction), consume (conditional update), revoke, expire, begin and complete use; invariants for P-TOKEN-01..02, P-AUDIT-01..02; header per data-model.md "Model"
- [X] T021 [P] [US1] Write the run workflow model in `services/agent-runtime/verification/run_workflow.qnt`: issueRunToken, executeInSandbox (ok, retryable error, worker loss, time bound), stop signal at each step, deleteSandboxPod, revokeRunToken, reportState with unbounded retry; legacy variants per patch marker (`delete-sandbox-pod`, `worker-loss-budget`, `execute-time-bound`); invariants P-WF-02, P-WF-03 and the bounded-response form of P-WF-01 (research.md R2; data-model.md "Legacy variants")
- [X] T022 [US1] Write the protocol model in `tools/verification/protocol/run_lifecycle.qnt`: import T019–T021 read-only, connect them only through contract actions (start, ingest chunks, report state, issue/revoke token, proxy request), add worker restarts and the unknown start outcome; properties P-WF-01 (liveness, weak fairness) and P-REC-01 (spec FR-001, FR-017; research.md R6)
- [X] T023 [US1] Implement `task verify:model PROFILE=<pr|full>` in `tools/verification/Taskfile.yml` through `run_check.py`: `quint verify` with Apalache for each invariant, the Quint TLC backend for the liveness properties (fallback if the pinned Quint has no TLC backend: transpile the model to TLA+ with Quint and run TLC from the pinned `tla2tools.jar` directly; record the path taken in `tools/verification/README.md`); model constants from data-model.md `BoundProfile.runs`, `BoundProfile.run_limit`, `BoundProfile.worker_restarts`, `BoundProfile.retries_per_step` (research.md R1, R2)
- [X] T024 [US1] Implement the readable counterexample in `tools/verification/counterexample.py` with a test in `tools/verification/tests/test_counterexample.py`: an ITF trace → a table of step, action, and changed variables per component (FR-004; data-model.md "Counterexample")
- [X] T025 [US1] Run `task verify:mutants` and `task verify:model PROFILE=pr`; fix model gaps until each mutant is killed and each property passes; then set status `proved`, `checks`, and `mutants` for the US1 properties in `tools/verification/properties.yaml` (data-model.md `Property.status`)

**Checkpoint**: US1 delivers proofs and counterexamples on its own. The MVP can stop here.

---

## Phase 4: User Story 2 - Keep the model and the code in agreement (Priority: P1)

**Goal**: Model-based conformance tests drive the real run store, the token SQL functions, and `RunWorkflow`. A history checker shows that each replay history is a path of the model.

**Independent Test**: quickstart.md Scenarios 3 and 5. `task verify:conformance PROFILE=pr` passes on `main` with at least 1,000 traces per component; a seeded code defect fails it.

### Tests for User Story 2 (seeded code defects first) ⚠️

- [X] T026 [P] [US2] List the seeded code defects per driver as patches in `tools/verification/code-mutants/<slice>/*.patch` (e.g. control-api: remove `AND state = 'running'` from `queries/runs/set_final_state.sql`; broker: drop `request_count < request_limit` in `consume_run_token`; agent-runtime: skip `revokeRunToken` on the stop path), and a `verify:code-defects` task that applies each in a temporary worktree and expects the driver to fail (SC-003)

### Implementation for User Story 2

- [X] T027 [P] [US2] Add `quint-connect` and `itf` as dev-dependencies in `services/control-api/Cargo.toml` and write the driver `services/control-api/tests/conformance/run_store.rs`: replay traces of `run_store.qnt` against `internal/store` on PostgreSQL (`tools/with-postgres.sh`), compare state after each step; add `task control-api:conformance` in `services/control-api/Taskfile.yml`
- [X] T028 [P] [US2] Add the dev-dependencies in `services/credential-broker/Cargo.toml` and write `services/credential-broker/tests/conformance/run_tokens.rs`: drive `queries/tokens/*.sql`, `consume_run_token`, `begin_credential_use`, `complete_credential_use` on PostgreSQL with canary tokens only; add `task credential-broker:conformance` in `services/credential-broker/Taskfile.yml` (FR-016)
- [X] T029 [P] [US2] Add the dev-dependencies in `services/agent-runtime/Cargo.toml` and write `services/agent-runtime/tests/conformance/run_workflow.rs`: script the fake activities of `tests/support/worker_fakes.rs` per trace step, send stop signals, restart the worker, use time skipping of the local Temporal test server; add `task agent-runtime:conformance` in `services/agent-runtime/Taskfile.yml` (FR-006)
- [X] T030 [US2] Make each driver deterministic: serial database access, controlled time, a differing step run again with the same seed before it is reported, no retries; report the failing sequence, its length, and its seed (contracts/check-cli.md "Reproducibility"; spec US2 scenario 2)
- [X] T031 [US2] Implement `task verify:conformance PROFILE=<pr|full>` in `tools/verification/Taskfile.yml`: call the three slice tasks with the trace count from data-model.md `BoundProfile.conformance_traces`, through `run_check.py`
- [X] T032 [P] [US2] Write failing tests for the history checker in `tools/verification/tests/test_history_trace.py`: a committed history maps to an accepted trace; a history without the `delete-sandbox-pod` marker uses the legacy variant; an edited history with a chunk after `reportState` is rejected; a history with `rtk_` fails the secret guard
- [X] T033 [US2] Implement `tools/verification/history_trace.py` and `task verify:history DIR=<path>` so T032 passes: map Temporal history events to `run_workflow.qnt` actions, pick the variant from patch markers, check the trace with Quint (research.md R3)
- [X] T034 [US2] Run `task verify:code-defects` and `task verify:conformance PROFILE=pr`; fix drivers until each seeded code defect fails and `main` passes; set status `conformance_checked` where a property has no model proof of its code (e.g. the SQL token rule) in `tools/verification/properties.yaml` (data-model.md `Property.status`)

**Checkpoint**: US1 and US2 work on their own; the proofs now validate the code.

---

## Phase 5: User Story 3 - Prove critical functions for all inputs (Priority: P2)

**Goal**: Kani proves redaction, reason sanitizing, and token, `runId`, and header validation for all inputs up to the stated bounds.

**Independent Test**: quickstart.md Scenario 4. `task verify:kani PROFILE=pr` passes; each Kani mutant fails its harness.

### Tests for User Story 3 (seeded defects first) ⚠️

- [X] T035 [P] [US3] Add Kani mutant variants behind `#[cfg(kani_mutant = "<id>")]` for `redact` (drop the `sk-ant-` rule) and `is_sensitive_field` in `libs/telemetry/src/lib.rs`, registered in `tools/verification/mutants/kani.yaml`
- [X] T036 [P] [US3] Add Kani mutant variants for `sanitize_reason` in `services/agent-runtime/internal/workflows/run.rs` and for the token validators in `services/credential-broker/internal/tokens/validate.rs` (after T037), registered in `tools/verification/mutants/kani.yaml`

### Implementation for User Story 3

- [X] T037 [US3] Extract the pure token-format, `runId`, and `x-api-key` header functions from `services/credential-broker/internal/tokens/mod.rs` and `services/credential-broker/internal/proxy/mod.rs` into `services/credential-broker/internal/tokens/validate.rs`, with no behaviour change; the existing tests stay green, including the credential tests in `services/credential-broker/tests/security/` (constitution I: an agent cannot read the credential); run them as the acceptance check of this task (research.md R4)
- [X] T038 [P] [US3] Write Kani harnesses for P-FN-01 and P-FN-04 (`redact`, `is_sensitive_field`) in `libs/telemetry/src/kani.rs` under `#[cfg(kani)]`, with symbolic UTF-8 inputs up to data-model.md `BoundProfile.kani_input_bytes`; record the bound and its reason in data-model.md `Property.bounds` of `tools/verification/properties.yaml`
- [X] T039 [P] [US3] Write Kani harnesses for P-FN-02 and P-FN-04 (`sanitize_reason`) in `services/agent-runtime/internal/workflows/run.rs` under `#[cfg(kani)]`
- [X] T040 [P] [US3] Write Kani harnesses for P-FN-03 and P-FN-04 (token format, `runId`, header extraction) in `services/credential-broker/internal/tokens/validate.rs` under `#[cfg(kani)]`
- [X] T041 [US3] Add `task <slice>:kani` to `libs/telemetry/Taskfile.yml`, `services/agent-runtime/Taskfile.yml`, `services/credential-broker/Taskfile.yml`, and `task verify:kani PROFILE=<pr|full>` plus the Kani part of `verify:mutants` in `tools/verification/Taskfile.yml`; failing inputs printed as hex through `secret_guard.py` (FR-016a)
- [X] T042 [US3] Implement `task verify:release-clean` in `tools/verification/release_clean.sh`: build each release binary and fail if a `kani_mutant` name or a mutant symbol occurs in it (FR-015a)
- [X] T043 [US3] Run `task verify:kani PROFILE=pr` and `task verify:mutants`; lower a bound only with a recorded reason; set P-FN-01..04 to `proved` in `tools/verification/properties.yaml` (data-model.md `Property.status`, `Property.bounds`)

**Checkpoint**: US1–US3 each work on their own. `task verify` runs all PR checks on a developer machine (SC-006).

---

## Phase 6: Environment Levels (Cross-Cutting; FR-021 to FR-023)

**Purpose**: Runtime forms of the properties in dev, test, and prod; light-only checks in prod; promotion gates.

### Tests first ⚠️

- [X] T044 [P] Write failing integration tests for the control-api probe function in `services/control-api/tests/integration/invariants.rs`: a seeded bad row per property gives count 1; the runtime role sees only `(property_id, violations)`; a session without `app.owner_id` still gets the counts; no owner or run id is returned (data-model.md `InvariantProbe.property_id`, `InvariantProbe.violations`)
- [X] T045 [P] Write failing integration tests for the broker probe function in `services/credential-broker/tests/integration/invariants.rs`: seeded bad rows for P-TOKEN-02 and P-AUDIT-03 give count 1 (FR-015 runtime-only mutant); counts only
- [X] T046 [P] Write failing contract tests for `GET /internal/v1/invariants` and `GET /internal/v1/health` in `services/control-api/tests/contract/invariants_api.rs` and `services/credential-broker/tests/contract/invariants_api.rs`: response shape, the four `503` reason codes, `stale` after 3 intervals, no record values (contracts/invariant-probe.md)
- [X] T047 [P] Write a failing NetworkPolicy test in `tools/checks/test-probe-network.sh`: rendered dev, test, and prod overlays allow `/internal/v1/*` only from `agents`; `agents-sandbox` has no path to it (FR-022)

### Implementation

- [X] T048 [P] Add migration `services/control-api/migrations/0004_invariants.sql` with `invariant_violations(max_running integer, max_run_age_seconds integer)` returning data-model.md `InvariantProbe.property_id` and `InvariantProbe.violations`, with `InvariantProbe.statement_timeout`, and query `services/control-api/queries/invariants/violations.sql`; hardening and the ADR-0017 exception per data-model.md "InvariantProbe"
- [X] T049 [P] Add migration `services/credential-broker/migrations/0005_invariants.sql` with `invariant_violations(max_pending_age_seconds integer)` returning data-model.md `InvariantProbe.property_id` and `InvariantProbe.violations`, with `InvariantProbe.statement_timeout`, and query `services/credential-broker/queries/invariants/violations.sql`
- [X] T050 Implement the probe timer, gauge, warning logs, and `GET /internal/v1/invariants` in `services/control-api/internal/invariants.rs`; report data-model.md `InvariantProbe.checked_at`; read data-model.md `InvariantProbe.interval_seconds` and `InvariantProbe.max_run_age_seconds` in `services/control-api/internal/config.rs`
- [X] T051 Implement the same in `services/credential-broker/internal/invariants.rs` and `services/credential-broker/internal/config.rs` with data-model.md `InvariantProbe.interval_seconds` and `InvariantProbe.max_pending_age_seconds`
- [X] T052 [P] Implement `GET /internal/v1/health` in `services/control-api/internal/health.rs` (`database`, `temporal`, and `worker`: pollers on the run task queue) and `services/credential-broker/internal/health.rs` (`database`), on the probe timer (data-model.md `DependencyHealth.name`, `DependencyHealth.status`, `DependencyHealth.checked_at`); agent-runtime gets no endpoint
- [X] T053 Add the probe configuration keys (data-model.md `InvariantProbe.interval_seconds`, `InvariantProbe.max_run_age_seconds`, `InvariantProbe.max_pending_age_seconds`) with their defaults to the base ConfigMaps in `services/control-api/deploy/base/` and `services/credential-broker/deploy/base/`; keep readiness and liveness on TCP; run `task config-rollout` (constitution VIII)
- [X] T054 Adjust `deploy/environments/base/network/` and the overlays so T047 passes; run `task k8s-manifests` and `task network-api-address`
- [X] T055 Measure idle CPU and memory of control-api and credential-broker on dev with the probe timers on and off (`task evals:measure -- --context k3s-apps --environment dev`, or the same metrics read with `kubectl top` over 30 min); record both results in `tools/evals/results/` and update the budgets in `services/control-api/service.yaml` and `services/credential-broker/service.yaml` only if the tolerance is exceeded (constitution VI)
- [X] T056 Implement `tools/verification/runtime.py` with tests in `tools/verification/tests/test_runtime.py`: `verify:probe` (reads both endpoints of control-api and credential-broker, exit 0/1/3, ≤ 1 min) and `verify:runtime` (refuses `prod` with exit 3; probe, e2e runs via `tools/e2e/us1_start_stream.sh`, history export to a temporary directory, `verify:history`, cross-slice token check, delete the directory, ≤ 15 min; data-model.md `Check.result` status `not_run` with a reason when the environment is undeployed) (contracts/check-cli.md, FR-022a)
- [X] T057 Make `tools/promote.sh dev` print the `task verify:runtime -- --context k3s-apps --environment dev` command; add a dev case for the printed command to `tools/checks/test-promote.sh` first (test-first); document it as a step in `deploy/environments/dev/README.md`
- [X] T058 Add a `verify:runtime` step after the gate in `.github/workflows/evals-test.yml` that checks only the runs the gate started and uploads only results (FR-022a)
- [X] T059 Extend `tools/promote.sh prod`: after the `evals-gate-test` check, require a passed `verify-weekly` run on `main` whose commit is the test digests' commit or an ancestor, ended at most 7 days (UTC) before the script runs; no bypass; add cases to `tools/checks/test-promote.sh` (FR-023)
- [X] T060 Document the prod post-promotion step (`task verify:probe -- --environment prod`; on exit 1 open an issue and decide about a rollback) in `deploy/environments/prod/README.md` (FR-022b)

**Checkpoint**: Each level runs its checks; prod runs light checks only.

---

## Phase 7: Weekly Full-Bound Run

**Purpose**: Full bounds and code mutation (FR-012, SC-003, SC-004)

- [X] T061 Implement `task verify:code-mutants` in `tools/verification/Taskfile.yml`: `cargo-mutants` on the `code` files of `tools/verification/properties.yaml` with the conformance tests as the test command; a surviving mutant in a covered line exits 1 (research.md R5)
- [X] T062 Implement `task verify:full` (all checks at profile `full`, plus `verify:code-mutants`, ≤ 2 h) in `tools/verification/Taskfile.yml`
- [X] T063 Create `.github/workflows/verify-weekly.yml`: schedule Monday on `main` plus `workflow_dispatch`, `timeout-minutes: 120`, calls `task verify:setup` and `task verify:full`, uploads results; job name used by T059; pinned actions as in `ci.yml`; run `task workflows`

---

## Phase 8: Governance, Documentation, and Polish

**Purpose**: ADR, constitution amendment, knowledge bundle, and acceptance

- [X] T064 [P] Write ADR-0021 with the `okf-generate` skill in `knowledge/architecture/decisions/adr-0021-formal-verification.md`: Quint, model-based conformance, Kani, environment levels, the ADR-0017 exception, the threat model; set ADR-0016 to `superseded` in `knowledge/architecture/decisions/adr-0016-verus-formal-verification.md` (FR-018, research.md R10)
- [X] T065 [P] Update arc42 in `knowledge/architecture/08-crosscutting-concepts.md` (verification levels), `10-quality-requirements.md` (properties), `11-risks-and-technical-debt.md` (bounds, trusted assumptions, `quint-connect` 0.1.x risk); run `task knowledge` and `task knowledge-graph`
- [X] T066 Amend `.specify/memory/constitution.md` to 3.1.0: the Principle VII formal-check rule, a Sync Impact Report, a migration plan (spec 001 properties → this feature); open it for maintainer approval (FR-020, research.md R9)
- [X] T067 Add a "Formal properties" section to `.specify/templates/spec-template.md`: each protocol or credential property, its kind (safety, liveness, function), and whether it needs a formal check; effective once T066 is approved (FR-019)
- [X] T068 [P] Update `AGENTS.md`: `task verify*` commands, the verify tools in Setup (pins in `ci.yml`), the levels table link (FR-018)
- [X] T069 [P] Add `verify` to `task checks` description and the tool list in the root `Taskfile.yml`; run `task spelling` and `task workflows`
- [X] T070 Run each scenario of `specs/002-formal-verification/quickstart.md` and record the results and timings (SC-004, SC-006, SC-008) in `tools/verification/README.md`
- [X] T071 Measure SC-005 once: a maintainer who did not write the model reads one counterexample per model; record the time per model in `tools/verification/README.md` — **Substitute done 2026-12-11**: an agent reader, not a human (SC-005 not measured); see `tools/verification/README.md` "Counterexample reading".
- [X] T072 Create the issue label for verification escapes (SC-007) and describe its use in `tools/verification/README.md`
- [X] T073 After the merge to `main`: tag the merge commit `telemetry-v0.2.3` (annotated, push the tag only; `libs/telemetry/README.md` Release), then set `tag = "telemetry-v0.2.3"` in control-api, agent-runtime and credential-broker, run `cargo update -p telemetry`, and run `task <component>:ci` (P-FN-01 fix reaches the services; until then the services run 0.2.2)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: no dependencies.
- **Foundational (Phase 2)**: depends on Phase 1. Blocks all stories.
- **US1 (Phase 3)**: depends on Phase 2.
- **US2 (Phase 4)**: depends on Phase 2 and on the component models T019–T021 of US1 (it replays their traces). It does not need T022–T025.
- **US3 (Phase 5)**: depends on Phase 2 only. It can run in parallel with US1 and US2.
- **Environment levels (Phase 6)**: depends on Phase 2; T056 needs T033 (history checker); T059 needs T063 (weekly job name); T055 (budget measurement) needs T050–T053 deployed to dev.
- **Weekly (Phase 7)**: depends on US1–US3 tasks for `verify:full`.
- **Polish (Phase 8)**: T064–T069 can start after Phase 2, except T067 (spec template), which waits for the approval of T066; T070–T072 need all earlier phases.

### Within Each Story

- Seeded defects (mutants) before models or harnesses are marked proved.
- Component models before the protocol model (T019–T021 → T022).
- Pure-function extraction before harnesses (T037 → T040, T036).
- Probe tests (T044–T047) before migrations and endpoints (T048–T054).

### Parallel Opportunities

- Phase 1: T004 and T005.
- Phase 2: T006, T009, T010, T012 in parallel; then T007, T011.
- US1: the three mutant sets T015–T017 and the three component models T019–T021.
- US2: the three drivers T027–T029; T032 with them.
- US3: T035 and the harnesses T038–T040 (T040 after T037).
- Phase 6: T044–T047 in parallel; T048 and T049; T052.
- Phase 8: T064, T065, T068, T069.

## Parallel Example: User Story 1

```text
Task: "T015 [US1] Run store mutants in tools/verification/mutants/P-RUN-*/, P-LIMIT-01/, P-CHUNK-*/"
Task: "T016 [US1] Token and audit mutants in tools/verification/mutants/P-TOKEN-*/, P-AUDIT-*/"
Task: "T017 [US1] Workflow and reconciler mutants in tools/verification/mutants/P-WF-*/, P-REC-01/"
Task: "T019 [US1] services/control-api/verification/run_store.qnt"
Task: "T020 [US1] services/credential-broker/verification/run_tokens.qnt"
Task: "T021 [US1] services/agent-runtime/verification/run_workflow.qnt"
```

## Parallel Example: User Story 2

```text
Task: "T027 [US2] services/control-api/tests/conformance/run_store.rs"
Task: "T028 [US2] services/credential-broker/tests/conformance/run_tokens.rs"
Task: "T029 [US2] services/agent-runtime/tests/conformance/run_workflow.rs"
Task: "T032 [US2] tools/verification/tests/test_history_trace.py"
```

## Parallel Example: User Story 3

```text
Task: "T038 [US3] libs/telemetry/src/kani.rs"
Task: "T039 [US3] Kani harness in services/agent-runtime/internal/workflows/run.rs"
Task: "T035 [US3] Kani mutants in libs/telemetry/src/lib.rs"
```

## Implementation Strategy

### MVP First (User Story 1 Only)

1. Phase 1 and Phase 2.
2. Phase 3 (US1): mutants, component models, protocol model.
3. **Stop and validate**: `task verify:model PROFILE=pr` and `task verify:mutants` pass; quickstart.md Scenario 2.
4. The PR gate already blocks merges on a broken property.

### Incremental Delivery

1. US1 → proofs of the protocol (MVP).
2. US2 → the proofs validate the code (the core of the request).
3. US3 → function proofs (can be built in parallel with US1).
4. Phase 6 → runtime checks per environment, light-only in prod, promotion gates.
5. Phase 7 → weekly full bounds and code mutation.
6. Phase 8 → ADR, constitution 3.1.0, documentation, acceptance measurements.

## Notes

- [P] tasks = different files, no dependency on an open task.
- Commit after each task or logical group; push only when asked.
- A seeded defect that no longer applies fails its check: update it with the model.
- User Story 4 (credential information flow, FR-008) is a later feature; `P-CRED-*` properties stay `not_covered` in the coverage list.

## Phase 9: Convergence

- [X] T074 CRITICAL: Give P-AUDIT-03 a formal check with a seeded defect (e.g. a bounded-pending property in `services/credential-broker/verification/run_tokens.qnt`), or record the deviation; then set an accurate status in `tools/verification/properties.yaml` and the README coverage state per Constitution VII (contradicts)
- [X] T075 CRITICAL: Record the open credential information-flow gap (no formal check until User Story 4) in the Complexity Tracking of `specs/001-tracer-bullet/plan.md`, as the 3.1.0 migration plan requires, per Constitution VII (contradicts)
- [X] T076 Prove the protocol model at ≥ 3 runs (pr) and ≥ 6 runs (full), e.g. with symmetry or state reduction, or amend FR-012a; make `run_check.py` record the constants actually applied per FR-012a (contradicts)
- [X] T077 Run `task verify:release-clean` in a CI verify part and check the binaries taken from the built images per FR-015a (missing)
- [X] T078 Add a seeded panic or overflow defect for P-FN-04 and enforce at least one registered mutant per P-FN property in `tools/verification/coverage.py` per FR-015 (partial)
- [X] T079 Extend conformance to the broker proxy path (audit before forward, P-AUDIT-01) and to the reconciler against their models per FR-005 (partial)
- [X] T080 Map every code state and event to a model name in each conformance driver; fail with the unknown name, with a test per US2/AC3 (partial)
- [X] T081 Add credential-broker and SQL code mutation to the weekly run, or record an exemption, per SC-003 (partial)
- [X] T082 Fetch and checksum the Temporal CLI and pre-pull the pinned PostgreSQL image in `task verify:setup`; use them in the conformance tasks per FR-016 (partial)
- [X] T083 Measure idle CPU and memory of control-api and credential-broker on dev with the probe timers on and off; record in `tools/evals/results/` per T055 and Constitution VI (missing)
- [ ] T084 Measure once and record in `tools/verification/README.md`: cold CI PR time, each weekly part, dev `verify:runtime` (≤ 15 min), prod `verify:probe` (≤ 1 min) per SC-004 and SC-008 (partial)
- [X] T085 Have a maintainer who did not write a model read one counterexample per model; record the times per SC-005 (partial)
- [X] T086 Restore the 3.1.0 Sync Impact Report and migration plan at the top of `.specify/memory/constitution.md`, marked approved, per Constitution Governance (Amendments) (contradicts)
- [X] T087 Add the P-CRED properties to `tools/verification/properties.yaml` with status `not_covered` per edge case "Properties that are not in a model" and FR-010 (missing)
- [X] T088 Bound the whole invariant probe (pool wait plus query) to 1 s in both services, or record a reason, per FR-022 (partial)
- [X] T089 Update `plan.md` Summary and Technical Context: TLC checks safety and liveness (Apalache too slow) per plan: tool decision (contradicts)
- [X] T090 Update the P-FN-01 note in `tools/verification/properties.yaml` to telemetry-v0.2.3 per T073 (partial)
- [X] T091 Route Formal check "no" in `.specify/templates/spec-template.md` through plan Complexity Tracking, and fix its in-force date to 2026-12-11, per Constitution VII (contradicts)
- [X] T092 Record the slice dependency on `tools/with-postgres.sh` and the verify cache as accepted, or provide the tooling per slice, per FR-017 and Constitution IX (partial)
- [X] T093 Add the conformance driver inputs (`worker_fakes.rs`, test SQL, slice Taskfile conformance and kani tasks, `Cargo.lock`) to the `verify` trigger set in `tools/checks/ci-changes.sh`, with tests, per FR-011 (partial)
- [X] T094 Replace the "working tree, not committed" sources in `knowledge/architecture/08-crosscutting-concepts.md` and `10-quality-requirements.md` with commit-pinned sources per T065 (partial)

## Phase 10: Convergence

- [ ] T095 CRITICAL: Close the P-AUDIT-03 deviation from Principle VII: add a broker step that ends pending records older than the configured age, then model P-AUDIT-03 with a seeded defect; or amend Principle VII through the constitution amendment process (runtime-monitor decision of 2026-12-12, plan.md Complexity Tracking) per Constitution VII (contradicts)
- [ ] T096 CRITICAL: Track the P-CRED-01/02 information-flow check (User Story 4, FR-008) as the follow-up feature that closes the spec 001 Complexity Tracking row per Constitution VII (contradicts)
- [ ] T097 Run `tools/verification/release_clean.sh` on the binaries taken from each built image in the CI `image` job per FR-015a (partial)
- [X] T098 Add the P-AUDIT-03 runtime-monitor gap to the Complexity Tracking of `specs/001-tracer-bullet/plan.md` per Constitution 3.1.0 migration plan item 5 (contradicts)
- [ ] T099 Add a pr part budget of at most 10 minutes per CI verify part in `tools/verification/bounds.yaml`, enforced like `full.part_budget`, per SC-004 and FR-013 (contradicts)
- [ ] T100 Add `cargo fetch --locked` per slice to `task verify:setup` and run the checks with `CARGO_NET_OFFLINE=true` per FR-016 and research R8 (partial)
- [ ] T101 Add `services/control-api/internal/reconcile.rs` to control-api code mutation (the run store driver now runs `reconcile_once`), or record a valid exclusion reason, per SC-003 (partial)
- [ ] T102 Drive the real workflow activities (`activities/{mod,sandbox,token}.rs`) in a conformance check, or record the gap in the P-WF-01/P-WF-03 notes, per FR-005 and US2/AC1 (partial)
- [ ] T103 Use controlled time (time-skipping test server) in `services/agent-runtime/tests/conformance/run_workflow.rs`, or record why real time is acceptable, per edge case "Flaky conformance step" and T030 (partial)
- [X] T104 Update the formal verification row of `knowledge/architecture/11-risks-and-technical-debt.md` (conformance, history checker, `verify:runtime`, weekly run, prod gate are built) with the `okf-generate` skill per FR-018 (contradicts)
- [X] T105 Update the P-TOKEN-02 status (`conformance_checked`) and the property counts in `knowledge/architecture/10-quality-requirements.md`, with current commit pins, per T065 (contradicts)
- [X] T106 Update the build state in the 3.1.0 Sync Impact Report migration plan of `.specify/memory/constitution.md` (property counts, conformance built) per Constitution Governance (contradicts)
- [X] T107 Mark Principle VII in the Constitution Check of `plan.md` as passed with recorded deviations (P-AUDIT-03, FR-012a) per plan: Constitution Check (contradicts)
- [X] T108 Record the P-AUDIT-03 runtime-monitor decision in ADR-0021 with the `okf-generate` skill per Constitution Workflow (partial)
- [ ] T109 Add the proxy-request contract action to `tools/verification/protocol/run_lifecycle.qnt` (`REQUESTS > 0`), or record in plan.md why the protocol leaves it out, per FR-001 and T022 (partial)
- [X] T110 Refresh the property counts in `tools/verification/README.md` (21 properties: 13 proved, 4 bounded, 1 conformance_checked, 3 not_covered) per T070 (contradicts)
- [X] T111 Add the Temporal CLI and PostgreSQL image pins to the verify tools line of `AGENTS.md` per FR-018 and T068 (partial)
- [ ] T112 Run `setup.sh check` before each verify part (model, Kani, exhaustive), so a tool that differs from its pin exits 3, per FR-014 and contracts/check-cli.md Reproducibility (partial)
- [ ] T113 Add the bounds of P-AUDIT-03 to `tools/verification/properties.yaml` and make `coverage.py` require `bounds` for each property, test first, per FR-010 (partial)
- [ ] T114 Add the source requirement link of each property to its invariant or temporal property in the models per FR-002 (partial)
- [X] T115 After a test redeploy on k3s-ci, run the evals-test gate with `verify:runtime`; until then record a `not_run` result for test, per FR-022a and edge case "Environment not available" (missing)
- [X] T116 Record the memory budget per check (`memory_budget`, exit 2 with limit "memory") in plan.md as a decision, per FR-013 and FR-014 (unrequested)
