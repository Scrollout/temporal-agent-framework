# Implementation Plan: Formal Verification of Framework Correctness

**Branch**: `002-formal-verification` | **Date**: 2026-12-11 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/002-formal-verification/spec.md`, plus plan input: "prod does not need all or heavy tests, only light ones (e.g. health checks); map formal verification to environments".

## Summary

Add formal verification for the tracer-bullet behaviour (spec 001) at three layers.
Then map each check to a verification level: local, PR, weekly, dev, test, or prod.

1. **Protocol proofs (US1)**: Quint models of the run store, the run tokens and audit, and the run workflow. One protocol model connects them. TLC (`quint verify --backend tlc`) checks the safety and the liveness properties, at the PR bounds (3 runs, limit 2, 2 restarts, 2 retries) and at double bounds each week.
2. **Conformance (US2)**: model-based tests replay Quint traces against the real code (PostgreSQL store, SQL token functions, `RunWorkflow` on a local Temporal test server). A history checker shows that each replay history is a path of the model.
3. **Function proofs (US3)**: Kani harnesses prove the `runId`, header, and sensitive-name rules for all inputs up to a stated size. Where Kani does not fit its budget (redaction, reason sanitizing, token format), bounded exhaustive tests check the same properties (spec FR-007, research.md R4).
4. **Environment mapping (plan input)**: proofs run on the commit in CI, and promotion carries them to each environment. dev and test run heavy runtime checks: e2e runs, history validation, and probes. prod runs only light, read-only invariant probes (counts per property), next to the existing health checks.

Each property has a seeded defect that must make its check fail. Otherwise CI blocks the merge.

## Technical Context

**Language/Version**: Quint (models; pin at T001), Rust 1.100.1 (drivers and Kani harnesses, existing toolchain), Python 3 (coverage and history tools, like `tools/evals`), SQL (probe functions).

**Primary Dependencies**:

- Quint CLI (npm), TLC (JVM; a JDK is pinned at T001). TLC runs from the pinned Apalache jar.
  Tool decision: TLC checks safety and liveness. Apalache was too slow: run store, 3 runs, 8 steps took 164 s (2026-12-11; `tools/verification/README.md`, Model checks).
- `quint-connect` and `itf` Rust crates (dev-dependencies only).
- Kani (`cargo kani`); cargo-mutants (weekly only).
- Existing: sqlx 0.9, temporalio-sdk 1.4 with the `testing` feature, proptest.

**Storage**: PostgreSQL 16 (existing). New: one read-only `SECURITY DEFINER` function per service database (migration `0004`/`0005`).

**Testing**: `cargo test` (conformance tests as their own test targets), `cargo kani`, `quint verify`, `quint test`, `pytest` for the Python tools.

**Target Platform**: Linux CI runners (GitHub-hosted for PR and weekly; self-hosted `k3s-ci` for the test level); k3s for the runtime probes.

**Project Type**: verification tooling plus small additions to existing services (Rust web services, Temporal worker).

**Performance Goals**: PR checks ≤ 10 min in total; weekly ≤ 2 h per job (SC-004); each probe query ≤ 1 s; ≥ 1,000 conformance traces per component per PR run (SC-003).

**Constraints**: no live model call, no cluster, and no credential for proofs (FR-016). Slices stay independent (FR-017, IX). No code branches on an environment name (VIII). Probes return counts only (constitution I, VII).

**Scale/Scope**: 19 properties (data-model.md), 4 models, 3 conformance drivers, 6 Kani-proved functions in 3 harness files, 6 probe properties in 2 services.

## Constitution Check

*GATE: must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Check | Before research | After design |
| --- | --- | --- | --- |
| I. Zero-knowledge credential | Models, traces, and results hold no credential. The history checker fails on `rtk_`/`sk-ant-`. Probes return counts only. Bounded exhaustive tests check redaction (P-FN-01, P-FN-02); Kani does not fit their budget. | PASS | PASS |
| II. Durable execution | The workflow does not change; the committed replay histories stay unchanged. The model includes worker restarts and retries (P-WF-01, P-WF-03). | PASS | PASS |
| III. Multi-agent composition | Not in scope: no primitive exists yet (spec Assumptions). Future primitives get models (FR-019). | N/A | N/A |
| IV. Isolation | No change to sandboxes or NetworkPolicies. Proofs run in CI, not in sandboxes. | PASS | PASS |
| V. Human control | No change to user control. The probe endpoint is internal and for operators. | PASS | PASS |
| VI. Budgets | The probe timer adds a small idle cost per service: one indexed count query, `SELECT 1`, and (control-api) two Temporal describe calls, every 5 min by default. A task measures idle CPU and memory with and without the timers on dev, because test (and its evals gate) is undeployed; `service.yaml` budgets stay unless the measurement says otherwise. | PASS | PASS (measured by a Phase 6 task) |
| VII. Test-first, observable | A seeded defect for each property comes before the property is marked proved. No live model calls. The probes emit a metric and logs without secrets. The constitution amendment adds formal checks (FR-020). One deviation is recorded in Complexity Tracking: FR-012a proves the protocol at 1 run only (amended 2026-12-12). The P-AUDIT-03 deviation is closed (T095): the broker sweeper ends old pending records, and a model check with seeded defects covers it. | PASS | PASS with a recorded deviation (FR-012a; Complexity Tracking); P-AUDIT-03 closed by T095 |
| VIII. Externalized configuration | The probe interval and thresholds come from configuration. Probe SQL is in `queries/`. Each environment runs the same probe code; only the pipeline differs by level. | PASS | PASS |
| IX. Vertical slices | Each slice owns its component model, its conformance test, and its probe. The root protocol model imports slice models; no slice imports root files. | PASS | PASS |
| Constraints: environments | prod gets light checks only, and no synthetic runs. Test data and histories stay in their environment's CI artifacts. Prod promotion needs a weekly verify pass (FR-023). | PASS | PASS |
| Workflow: ADR, Constitution Check | ADR-0021 supersedes ADR-0016 (proposed). The constitution goes 3.0.1 → 3.1.0 with its full amendment steps. | PASS | PASS |

Result: no unjustified violation. Deviations from simpler options, and the two Principle VII deviations, are in Complexity Tracking.

## Verification levels (environment mapping)

Detail and rationale: [research.md](research.md), R7.

| Level | Proofs (Quint, Kani) | Mutants | Conformance | History validation | Invariant probes | Synthetic runs |
| --- | --- | --- | --- | --- | --- | --- |
| local | PR bounds | model + Kani | yes | committed histories | — | — |
| PR (CI) | PR bounds | model + Kani | yes (≥1,000 traces) | committed histories | — | — |
| weekly (CI) | full bounds | model + Kani + code (cargo-mutants) | yes (≥10,000 traces) | committed histories | — | — |
| dev | inherited (digest → commit) | — | — | exported e2e histories | yes | yes (e2e, mock model) |
| test | inherited | — | — | exported eval histories | yes | yes (existing evals gate) |
| prod | inherited + weekly gate on promotion | — | — | — | **yes, light only** + dependency health | **no** |

## Project Structure

### Documentation (this feature)

```text
specs/002-formal-verification/
├── plan.md              # This file
├── research.md          # Phase 0: R1–R10
├── data-model.md        # Phase 1: properties, models, bounds, checks, probes
├── quickstart.md        # Phase 1: validation scenarios
├── contracts/
│   ├── check-cli.md         # Verification commands, exit codes, output
│   └── invariant-probe.md   # GET /internal/v1/invariants and the probe command
└── tasks.md             # Phase 2 (/speckit-tasks)
```

### Source Code (repository root)

```text
tools/verification/                   # Root tool (like tools/evals); depends on slices, never the reverse
├── Taskfile.yml                      # verify, verify:ci, verify:full, verify:model, ... (contracts/check-cli.md)
├── README.md                         # Levels table (FR-021), how to read a counterexample
├── properties.yaml                   # Coverage list (FR-010)
├── bounds.yaml                       # Profiles pr and full, time budgets (FR-012a, FR-013)
├── protocol/run_lifecycle.qnt        # Imports the three slice models; connects them by contract
├── mutants/<property-id>/*.qnt       # Seeded defects for the models (FR-015)
├── coverage.py                       # verify:coverage
├── history_trace.py                  # Replay/exported history → model actions → quint check
├── runtime.py                        # verify:probe and verify:runtime (refuses prod for runtime)
├── tests/                            # pytest for the Python tools
└── results/                          # git-ignored check results

services/control-api/
├── verification/run_store.qnt        # Component model (owned by the slice)
├── tests/conformance/run_store.rs    # quint-connect driver on PostgreSQL
├── migrations/0004_invariants.sql    # invariant_violations(max_running, max_run_age)
├── queries/invariants/violations.sql
├── internal/invariants.rs            # Timer, gauge, GET /internal/v1/invariants
└── internal/health.rs                # GET /internal/v1/health (database, Temporal, worker pollers)

services/credential-broker/
├── verification/run_tokens.qnt
├── tests/conformance/run_tokens.rs   # Drives the SQL functions on PostgreSQL
├── migrations/0005_invariants.sql
├── queries/invariants/violations.sql
├── internal/invariants.rs
├── internal/health.rs                # database
└── internal/tokens/validate.rs       # Pure token/runId/header functions + #[cfg(kani)] harnesses

services/agent-runtime/
├── verification/run_workflow.qnt
├── tests/conformance/run_workflow.rs # quint-connect driver: scripted fake activities, stop, restart
└── internal/workflows/run.rs         # #[cfg(kani)] harness for sanitize_reason

libs/telemetry/src/kani.rs            # #[cfg(kani)] harnesses for redact, is_sensitive_field

.github/workflows/ci.yml              # Job verify; image needs verify; tool pins
.github/workflows/verify-weekly.yml   # Schedule + dispatch: task verify:full-<part>, one parallel job per part
.github/workflows/evals-test.yml      # Adds: task verify:runtime on k3s-ci
tools/checks/ci-changes.sh            # verify output for model and covered-code paths
tools/promote.sh                      # prod: evals gate, then a passed verify-weekly run (≤ 7 days); dev: prints verify:runtime
.specify/memory/constitution.md       # 3.1.0: Principle VII formal-check rule
knowledge/architecture/decisions/adr-0021-formal-verification.md
```

**Structure Decision**: the existing layout (ADR-0009) is kept. The root tool goes to `tools/verification/`, next to `tools/evals/`. Each slice gets a `verification/` directory for its own model, and a `tests/conformance/` target. No new deployable component is added. The probes are part of the existing services.

## Phases (for /speckit-tasks)

1. **Setup**: pin the tools, add `tools/verification/` and its Taskfile, and add the CI job `verify` (empty coverage list → fails, test-first).
2. **US1 models**: the run store, run token, and workflow models with their properties and mutants, then the protocol model. Mutants are written before properties are marked proved.
3. **US2 conformance**: the three drivers and the history checker. A seeded code defect per driver (scratch scenarios in quickstart).
4. **US3 Kani**: extract the pure functions (no behaviour change, existing tests green), then the harnesses and the Kani mutants.
5. **Environment levels**: probe migrations and endpoints (test-first: seeded bad rows), dependency health endpoints, a NetworkPolicy test (no access from the sandbox), `verify:probe`, `verify:runtime`, the dev and test pipeline steps, `image` needs `verify`, `verify:release-clean`, and the prod gate in `promote.sh`.
6. **Weekly**: `verify-weekly.yml`, full bounds, and cargo-mutants.
7. **Governance**: ADR-0021, ADR-0016 superseded, arc42 updates, constitution 3.1.0, and an `AGENTS.md` line for `task verify`.

## Confirmed decisions (owner, 2026-12-11)

1. Kani replaces Verus for function-level proofs. ADR-0021 supersedes ADR-0016.
2. control-api and credential-broker get invariant probes (new runtime code, read-only).
3. T001 pins the tool versions (Quint, Apalache, JDK, Kani, `quint-connect`, cargo-mutants).
4. The prod gate and the prod probe are built and tested offline only, because prod is undeployed.

Checklist review (2026-12-11; the owner delegated these choices):

5. prod light checks = invariant probes + a new dependency health endpoint; readiness stays on TCP.
6. Exported histories stay on the runner of their environment; only results leave it.
7. A prod violation → an issue + an operator decision about a rollback; alerting waits for a telemetry backend.
8. No bypass of the weekly gate; rerun it on demand.

Decision of 2026-12-12 (FR-013, FR-014; T116):

9. Each check has a memory budget besides its time budget: `memory_budget` in `tools/verification/bounds.yaml` (`pr` default 4 GiB, `full` default 6 GiB; an entry per check may raise it).
   `run_check.py` sums the resident memory of the check processes. Above the budget it ends the check: result `timeout`, limit `memory`, exit 2.
   A memory result is an environment result, apart from property results (FR-014). If less memory is available than the budget: the check does not start (`not_run`, exit 3).
   Reason: the WSL VM of the developer machine ran out of memory twice on 2026-12-11 during model checks. A budget per check stops one check, not the machine.

## Complexity Tracking

| Deviation | Why needed | Simpler alternative rejected because |
| --- | --- | --- |
| Two verification tool families (Quint + JVM checkers, Kani) instead of one | Protocol properties need interleavings and crashes; function properties need all byte inputs. Neither tool does both. | One tool only: Quint cannot check Rust functions; Kani cannot model a distributed protocol with restarts. |
| Kani instead of Verus (ADR-0016, proposed) | Proofs on unchanged code, bounded by input size as the spec asks, with `str` support. | Verus: needs a rewrite inside `verus!` and has weak `str` support. ADR-0021 records the change. |
| FR-012a: protocol properties proved at 1 run; 3 and 6 runs by random search only (T076, amended 2026-12-12) | TLC proves 1 run in 22 s; 2 runs exceed 6.8 million states after 240 s; 3 and 6 runs need days. | An abstraction model (1 run plus a counter of the others): a larger change of the run store model and its driver; kept as a later option. |
| The audit sweeper: new product code in credential-broker (T095, owner decision 2026-12-12 "add a sweeper"; replaces the runtime-monitor decision of T074) although the spec adds "checks only" | P-AUDIT-03 needs a step that ends old `pending` records: without it the code does not ensure the property, and no sound model check exists. The sweeper (`internal/sweep.rs`, migration `0006`) ends each `pending` record older than `INVARIANT_MAX_PENDING_AGE_SECONDS` − `BROKER_AUDIT_SWEEP_INTERVAL_SECONDS` − 5 s with outcome `unknown_result`. `quint-safety-run-audit` checks P-AUDIT-03 under a timing assumption (a sweep each interval succeeds); `mbt-run-tokens` drives the real sweep; status `conformance_checked`. The probe still counts old records: it detects a broken assumption (broker or database down). | Keep P-AUDIT-03 as a runtime monitor without a formal check: a deviation from Constitution VII. Amend Principle VII: no reason to weaken the rule when a small step makes the property true. |
| New runtime code in two services (probes and dependency health in control-api and credential-broker) although the spec adds "checks only" | The plan input asks for light checks in prod; the proofs alone cannot see platform or configuration drift. | Probe through direct SQL from an operator script: needs a database role that bypasses RLS and reads row data in prod. |
| Root protocol model imports slice models | No duplicated state machine, so no drift between models. | A copy per level: two models of one component drift (the risk that US2 exists to remove). |
| Slice tasks use files outside the slice (FR-017, Constitution IX): `conformance` and `test` call `../../tools/with-postgres.sh`; `conformance` and `kani` take Quint and cargo-kani from the verify cache of `task verify:setup` (`VERIFY_CACHE`, outside the checkout). Accepted 2026-12-12 (T092). | The script is test tooling, not slice code: it starts a throwaway PostgreSQL at the single pin (ADR-0011). The cache holds pinned, checksummed tools once per machine (FR-016). Each task also accepts its own input: a set `*_TEST_DATABASE_URL` skips the script; `quint` or `cargo kani` on `PATH` replaces the cache. A moved slice keeps its build, tests, and deploy; it supplies the database URL and the tools. | A copy of the script and of the tool setup in each slice: three copies of one pin and one checksum list drift. A tool install inside each slice: three downloads of the same JDK, Quint, and Kani. |
