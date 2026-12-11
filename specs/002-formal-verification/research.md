# Research: Formal Verification of Framework Correctness

**Feature**: [spec.md](spec.md) | **Plan**: [plan.md](plan.md) | **Date**: 2026-12-11

Each section gives the decision, the rationale, and the alternatives.
Versions marked "pin at T001" are pinned in `.github/workflows/ci.yml` by the first task, like the other tools (AGENTS.md, Setup).

## R1. Protocol model language and checkers (User Story 1)

**Decision**: Quint (a typed language with TLA semantics).

- Safety properties (invariants): `quint verify` with Apalache, a bounded symbolic model checker. Apalache runs on the JVM, and `quint verify` downloads and runs it.
- Liveness properties (e.g. "an ended run is eventually cleaned up"): TLC, through the Quint TLC backend, with explicit fairness on the worker and reconciler actions.
- Fast feedback: `quint run` (random simulation) during local edits.
- Pins: the Quint, Apalache, and JDK versions are pinned at T001. Apalache 0.63.0 (2026-11-09) is the newest release found on 2026-12-11.

**Rationale**:

- Quint traces use the ITF JSON format, and a Rust crate replays them against code (R3). One language serves both proof and conformance.
- TLA semantics fit an asynchronous, distributed protocol: interleaved steps, crashes, and retries.
- Quint has types and a test runner, so seeded defects and unit tests of the model are cheap.

**Alternatives considered**:

- TLA+ with TLC only: no types, a weaker test runner, and no ready conformance link to Rust.
- P language: good for testing actors, but it gives systematic testing, not proofs, and it has a .NET toolchain.
- Stateright (a Rust model checker): the model and the code would share one language. Rejected: weak liveness support, and the model would drift into the code style instead of the contract.
- Alloy: good for structure, weaker for long interleaved traces.

## R2. Liveness under bounds

**Decision**: state each liveness property with weak fairness on the actions "worker runs a workflow task" and "reconciler runs". Check it with TLC at the PR bounds (FR-012a).
Each component model also proves a bounded-response safety property: in each state where no action is enabled, the run is final, its sandbox is deleted, and its token is revoked.

Platform guarantees (FR-009) are listed concretely in each model header: [data-model.md](data-model.md), "Model".

**Rationale**: the bounded-response form runs in Apalache too. So a defect is found even if the TLC run exceeds its time budget.
Workflow retries are bounded (`EXECUTE_MAX_ATTEMPTS`, `MAX_WORKER_LOSSES`, `SHORT_ACTIVITY_MAX_ATTEMPTS`). The model scales them down to the PR bounds; each scaled constant is listed in the model's assumptions (FR-009).

`reportState` retries without an attempt limit (T120). Its liveness needs fairness on "control-api is reachable". This is a stated assumption, not a proof.

**Alternatives considered**: liveness with Apalache only. Rejected: Apalache's temporal-property support is limited and the Quint docs list temporal properties only for TLC.

## R3. Conformance between model and code (User Story 2)

**Decision**: model-based testing with ITF traces.

- `quint run --mbt` generates traces of a component model, with the action name and the nondeterministic choices in each step.
- The `quint-connect` Rust crate (0.1.x; pin at T001) replays each trace in a Rust test. The test drives the real component and compares its observed state with the model state after each step.
- A seed (`QUINT_SEED`) makes each run reproducible (FR-014).
- Each run uses at least 1,000 traces (SC-003). The shortest failing trace is reported (Quint simulation reports the first violation; the driver reports its length and steps).

Drivers per component:

| Component | Real code under test | Environment of the test |
| --- | --- | --- |
| Run store (control-api) | `internal/store` on PostgreSQL with the production migrations and roles | `tools/with-postgres.sh` (local container) |
| Run tokens and audit (credential-broker) | `queries/tokens`, `queries/proxy`, and the SQL functions `consume_run_token`, `begin_credential_use`, `complete_credential_use` | `tools/with-postgres.sh` |
| Run workflow (agent-runtime) | `RunWorkflow` with scripted fake activities (`tests/support/worker_fakes.rs`), stop signals, and worker restarts | local Temporal test server (`AGENT_RUNTIME_TEST_TEMPORAL=download`), no cluster |

**Second link (history trace validation)**: a checker maps each committed replay history (`services/agent-runtime/tests/replay/histories/*.json`) to a sequence of model actions. The model must accept the sequence. The same checker reads histories exported from dev and test (R7). It needs no Temporal server.

**Legacy histories**: histories recorded before a versioning patch are checked against the legacy variant of the workflow model that matches their patch markers (data-model.md, "Legacy variants").

**Risk**: `quint-connect` is at 0.1.x, and its API can change. Fallback: a small driver on the `itf` crate that reads ITF JSON directly. The risk goes to arc42 section 11.

**Rationale**: the model drives the code, so the conformance check covers interleavings that the model checker proved safe. Replayed histories show that real executions are paths of the model.

**Alternatives considered**:

- Hand-written tests per property: they miss interleavings. This is the current state.
- Code generation from the model: it does not fit async Rust services.
- Runtime refinement checking in production: too heavy for prod (R7).

## R4. Function-level proofs (User Story 3)

**Decision**: Kani (a bounded model checker for Rust; pin at T001), not Verus.

Harnesses (`#[kani::proof]`, under `#[cfg(kani)]`, so normal builds do not change):

| Function | Properties | PR bound | Weekly bound |
| --- | --- | --- | --- |
| `telemetry::redact` | No output contains `sk-ant-` or `rtk_` followed by a word character. No panic, overflow, or out-of-bounds access. The output is unchanged if nothing matches. | inputs up to 12 bytes | 20 bytes |
| `telemetry::is_sensitive_field` | It matches each sensitive name in any casing and with `-` for `_`. No panic. | 16 bytes | 32 bytes |
| `agent-runtime` `sanitize_reason` | No output contains a secret marker. The output is at most `MAX_FAILURE_REASON_CHARS` characters. No panic. | 16 bytes | 32 bytes |
| credential-broker token format, hash input, and `runId` validation | An accepted `runId` is non-empty and at most `MAX_RUN_ID_LEN`. A token has the `rtk_` prefix and 43 base64url characters. No panic. | 16 bytes | 64 bytes |
| credential-broker request header extraction (the run token from `x-api-key`) | The extracted value is never logged or returned. It is the header text itself: not empty, and each byte visible ASCII or a tab. Any other value gives no token. The prefix `rtk_` is not checked here: the database lookup (by token hash) rejects each value that is no active token. No panic. | 16 bytes | 32 bytes |

- Pure parts that are inline in async handlers today move into small synchronous functions first, with the same behaviour and the existing tests.
- The token check rule (`consume_run_token`) is SQL. Kani cannot check it. The run-token model (US1) proves it, and the PostgreSQL conformance check (US2) links it to the code. The coverage list states this (FR-010).
- If a harness exceeds its time budget at its bound: lower the bound and record the reason in the coverage list.
- If a harness does not fit its time or memory budget even at a 1-byte input: a bounded exhaustive test replaces it (spec FR-007).
  - The test is a plain Rust unit test in the slice. It checks the property of the harness for every input up to a length over a small alphabet.
  - The alphabet holds the characters that the function branches on, one other letter, a digit, a space, a non-ASCII character, and each marker as one symbol.
  - Bounds: `bounds.yaml` `exhaustive_length` (pr and full). The coverage list records the alphabet and the bound.
  - The property status is `bounded`, not `proved`. The seeded defects of the harness must make the test fail.
  - Measured 2026-12-11 (Kani 0.68.0): `redact`, `sanitize_reason`, and `format_token` need this fallback (`tools/verification/kani.yaml`, `blocked`).

**Rationale**:

- The spec asks for a proof "for all inputs up to a stated size". Kani gives exactly this, on unchanged Rust code.
- Kani also proves the absence of panics, overflow, and out-of-bounds access, with no extra annotation.
- The redaction scanner works on bytes and does not use regex, so bounded symbolic execution can handle it.
- Verus (ADR-0016, status `proposed`) needs the functions rewritten inside `verus!`. Its string support is limited, and the redaction code is string-heavy.

**Alternatives considered**:

- Verus: unbounded proofs, but it needs a rewrite and has weak `str` support. It stays an option for later pure numeric code. ADR-0016 becomes superseded.
- Prusti and Creusot: they need annotations and give less tool support for `str`.
- Proptest and fuzzing (existing): sampling, not proofs. They stay as they are.
- Bounded exhaustive tests: every input up to a small length over a small alphabet. Not a proof for all inputs, but no sampling either. Used only where Kani does not fit (see above).

## R5. Seeded defects (mutation checks; FR-015)

**Decision**:

- **Release builds**: mutants live in `.qnt` files outside the slices' code, or behind `#[cfg(kani_mutant = ...)]` / `#[cfg(test)]`. `task verify:release-clean` builds each release binary and fails if a mutant `cfg` name occurs in it (FR-015a).
- **Model mutants** (pull request): each property has one or more mutant files in `tools/verification/mutants/<property-id>/`. A mutant is a small Quint module that overrides one action of the model. The mutation task checks each mutant, and the check of its property must fail. If any mutant survives: exit 1, and CI blocks the merge.
- **Kani mutants** (pull request): each harness has a seeded-defect variant behind `#[cfg(kani_mutant = "<id>")]`. The task runs it, and the harness must fail.
- **Code mutants for conformance** (weekly): `cargo-mutants` (pin at T001), limited to the store, token, and workflow files. The conformance tests are the test command. Each surviving mutant is listed in the weekly report. A surviving mutant in a line that a property covers fails the weekly run.

**Rationale**: model and Kani mutants are fast (seconds each), so they fit the pull request budget. Code mutants need a rebuild per mutant, so they fit the weekly run.

**Alternatives considered**: code mutants on each pull request. Rejected: too slow for the 10-minute budget (SC-004).

## R6. Location of models and slice independence (constitution IX, FR-017)

**Decision**:

- Each slice owns the model of its own component, next to its code: `services/<slice>/verification/*.qnt`. The slice's conformance test reads only this file. The slice stays movable to its own repository.
- The cross-slice protocol model is in `tools/verification/protocol/`. It imports the slice component models by relative path and connects them only through the published contracts (`api/v1`, internal contracts).
- Direction of dependency: `tools/verification` → slices, never slices → `tools/verification`. The same rule holds for `tools/evals` today.

**Rationale**: there is no copy of a state machine, so the models cannot drift from each other. A slice that moves takes its model with it. Only the root tool needs a new import path.

**Alternatives considered**: one monolithic model at the root. Rejected: a slice would depend on a root file for its conformance test (IX).

## R7. Mapping to environments (plan input, FR-021 to FR-023)

**Principle**: proofs are properties of a commit, not of an environment. They run in CI on the commit.
Environments run the same artifact (constitution VIII), so they inherit the proofs through the promotion chain: digest → CI run → commit.
In each environment, runtime checks watch the same properties on real data, scaled to the role of the environment.

| Level | Where | Trigger | Checks | Weight and budget |
| --- | --- | --- | --- | --- |
| **local** | developer machine | `task verify` | All checks at PR bounds | Same as PR |
| **PR** | CI (GitHub-hosted) | pull request or push that changes a model, a mutant, or the code a model describes | Quint safety + liveness (PR bounds), model mutants, Kani (PR bounds) + Kani mutants, conformance (≥1,000 traces per component), history trace validation | ≤ 10 min (SC-004). Blocks merge and blocks `image-digests` |
| **weekly** | CI (GitHub-hosted), schedule + `workflow_dispatch` | Monday, on `main` | All checks at full bounds (FR-012a), code mutants (`cargo-mutants`) | ≤ 2 h per job (one job per part). A failure blocks prod promotion |
| **dev** | k3s-apps (the only deployed environment) | after each ArgoCD sync of a promoted digest, and on demand | Full invariant probes (control-api, broker), e2e scripts with history export + history trace validation, cross-slice check (each ended run has a revoked token) | Heavy is allowed: synthetic runs, the mock model |
| **test** | k3s-ci, in the `evals-test` workflow | after each promotion to test | Same as dev, on the eval runs that the gate already starts | Inside the existing gate (≤ 45 min) |
| **prod** | k3s-apps (undeployed since 2026-12-10) | after each promotion, then on a timer in each service | **Light only**: invariant probes (counts per property) and dependency health checks (database, Temporal). No synthetic run, no history export, no model check, no cross-slice data | Each probe ≤ 1 s, read-only; the probe command ≤ 1 min (SC-008) |

**Invariant probes (FR-022)**:

- Each service owns its probes and its database (IX). A `SECURITY DEFINER` SQL function `invariant_violations()` returns rows `(property_id, violations)`, counts only. It never returns a run id, a prompt, an owner, or a token hash. It follows the existing pattern of `consume_run_token`.
- The service runs it on a timer. The interval and the age thresholds come from configuration (VIII). The service records the gauge `<service>.invariant.violations` with the fixed attribute `property`, and logs a warning for each count above 0.
- An internal endpoint `GET /internal/v1/invariants` returns the same counts, for the post-promotion probe (`task verify:probe -- --context <ctx> --environment <env>`).
- Readiness does not depend on a probe. A violation is a signal, not an outage (FR-022).
- Probe properties: see [data-model.md](data-model.md), `InvariantProbe`. Rules that a database constraint already enforces (e.g. `ended_at` matches the state) are left out.

**Dependency health checks (checklist review)**: the services have only TCP socket probes today. control-api and credential-broker get `GET /internal/v1/health`; control-api also reports the agent-runtime worker through the pollers of the run task queue, because agent-runtime has no HTTP listener (contract: [contracts/invariant-probe.md](contracts/invariant-probe.md)). Readiness stays on TCP, so a slow dependency does not become an outage loop.

**Histories stay in their environment (checklist review)**: dev and test histories hold prompts. `verify:runtime` validates them on the runner of their environment and uploads only results. This keeps the constraint "data does not cross environments".

**Trigger per level**:

- dev: no CI runner watches dev. `tools/promote.sh dev` prints the `task verify:runtime` command; the dev README lists it as a step after each sync.
- test: a step in `evals-test.yml`, after the evals gate. It checks only the runs that the gate started. `evals-test.yml` has no `pull_request` trigger, so no PR code reaches `k3s-ci`.
- prod: the operator runs `task verify:probe` after each promotion. The service timers keep the gauge current.
- Undeployed environment or offline runner: the level records `not_run` with the reason. The prod gate still applies.

**Response to a violation in prod**: prod has no telemetry backend yet (ADR-0013: `debug` exporter). The probe command after a promotion is the active signal. On exit 1: open an issue and decide about a rollback with `tools/promote.sh` and the previous digests. Nothing rolls back by itself. Alerting comes with a telemetry backend.

**Rollouts**: the probe reads through the Service, so any pod answers. The SQL function has its own migration; old and new versions call the same function.

**No branch on the environment name (VIII)**: the services run the same probes in each environment. Only the pipeline differs: the dev and test pipelines start synthetic runs and export histories, and the prod pipeline does not. The weight is a property of the pipeline, not of the code.

**Promotion (FR-023)**:

- The CI job `image` needs the job `verify`, so `image-digests` exists only for a commit with passed PR checks. This covers dev and test.
- `tools/promote.sh prod` checks the existing `evals-gate-test` first. Then it needs a passed `verify-weekly` run on `main`:
  - its commit is the commit of the test digests or an ancestor of it;
  - its end time (GitHub API, UTC) is at most 7 days before the script runs.
- A failed weekly run blocks only prod. There is no bypass: start `verify-weekly` again with `workflow_dispatch` (≤ 2 h).

**Alternatives considered**:

- The same checks in each environment: rejected by the plan input. Synthetic runs and history export in prod would cost budget and touch user data.
- No runtime checks in any environment: the proofs would not see a defect in configuration or platform behaviour, e.g. a Temporal setting that breaks an assumption (FR-009).
- Probes that fail readiness: an invariant violation would then become an outage loop.

## R8. CI integration and time budgets (FR-011 to FR-014)

**Decision**:

- New CI job `verify` in `.github/workflows/ci.yml`. It calls `task verify:ci`. `tools/checks/ci-changes.sh` gets a `verify` output for the paths `tools/verification/**`, `services/*/verification/**`, and the code files that the coverage list names.
- New workflow `.github/workflows/verify-weekly.yml` (schedule + `workflow_dispatch`). It calls `task verify:full`.
- Each check has a `timeout-minutes` value and a per-check time budget in `tools/verification/bounds.yaml`. If a check exceeds its budget, the task exits 2 (FR-013): an environment result, reported apart from property results (FR-014).
- Tool versions and SHA-256 checksums are pinned in `ci.yml` (QUINT_VERSION, APALACHE_VERSION, JDK_VERSION, KANI_VERSION, CARGO_MUTANTS_VERSION), as `TASK_SHA256` is today. `task verify:setup` fetches them once; the checks then run offline (FR-016). Each run records the seed of each simulation (FR-014).

## R9. Constitution amendment (FR-020)

**Decision**: version 3.0.1 → 3.1.0 (MINOR: guidance is materially expanded).
Principle VII gets one rule: "If a spec lists a protocol property or a credential property: it MUST have a formal check, with at least one seeded defect that makes the check fail."
The amendment needs a Sync Impact Report, a migration plan (the properties of spec 001 → this feature), maintainer approval, and ADR-0021.

## R10. Architecture decision (FR-018)

**Decision**: write ADR-0021 "Formal verification: Quint models, model-based conformance, Kani proofs, and environment levels" with the `okf-generate` skill.
Set ADR-0016 to `superseded` by ADR-0021.
ADR-0021 also records the exception to ADR-0017 (the probe function reads across owners and returns counts only) and the threat model (spec Assumptions).
Update `AGENTS.md`: the new `task verify*` commands and the new setup tools (FR-018).
Update arc42 sections 08 (crosscutting: verification levels), 10 (quality requirements: properties), and 11 (risks: bounds, trusted assumptions).
