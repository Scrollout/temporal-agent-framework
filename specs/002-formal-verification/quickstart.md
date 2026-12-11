# Quickstart: Formal Verification

**Feature**: [spec.md](spec.md) | **Commands**: [contracts/check-cli.md](contracts/check-cli.md)

## Prerequisites

- The setup in `AGENTS.md`, plus the tools that `.github/workflows/ci.yml` pins for verification: Quint, JDK (for Apalache and TLC), Kani, cargo-mutants.
- Docker, for `tools/with-postgres.sh`.
- No cluster and no credential for scenarios 1 to 5 (FR-016).

## Scenario 1: all PR checks pass on `main` (US1, SC-001)

```bash
task verify
```

Expected: each check prints `pass`, and the exit code is 0. Each `pr` property in `tools/verification/properties.yaml` has status `proved`, `bounded`, or `conformance_checked`.
CI runs the parts in parallel: the slowest part takes under 10 minutes (SC-004). Locally the parts run in sequence.

## Scenario 2: a seeded defect gives a counterexample (US1, SC-002, SC-005)

```bash
task verify:mutants
```

Expected: each mutant makes its check fail, and the task exits 0. Each summary line reports no survivor, e.g. `model mutants: 19 of 19 killed`.
To see one counterexample: run the safety check on the mutant `P-RUN-01/stop-overwrites-final`, in `tools/verification` (tools on `PATH`: `eval "$(./setup.sh env)"`, and `QUINT_HOME` as in the Taskfile):

```bash
python3 model_check.py check quint-safety-run-store --mutant mutants/P-RUN-01/stop-overwrites-final.qnt --step step --property P-RUN-01
```

It prints the steps from the start state to a `completed` run that becomes `stopped`.

## Scenario 3: the code differs from the model (US2, SC-003)

1. The seeded defect `tools/verification/code-mutants/control-api/final-state-overwritten.patch` removes `AND state = 'running'` from `services/control-api/queries/runs/set_final_state.sql`.
2. In `tools/verification`, with the tools on `PATH` as in scenario 2: run `python3 code_defects.py --only control-api/final-state-overwritten` (or `task verify:code-defects` for all defects).
   It applies the patch in a temporary worktree, adds the `.sqlx/` entry of the changed query, and runs `task conformance` of the slice.
   An edit by hand followed by `task control-api:conformance` does not build: the `.sqlx/` offline data has no entry for the new query text.

Expected: the defect is `killed`, and the exit code is 0. The log `results/code-defect-control-api-final-state-overwritten.log` names the seed, the trace, and the failed step, e.g. `setFinalStep` with `st: "stopped"` on a final run.
It shows the model state (unchanged, e.g. `failed`) and the observed state (e.g. `stopped`). The step depends on the seed.

## Scenario 4: a function-level proof finds a leaking input (US3)

1. In a scratch branch, remove the `sk-ant-` rule from `telemetry::redact`.
2. Run `task verify:exhaustive` (or `cargo test --lib exhaustive` in `libs/telemetry`).

Expected: exit 1, with a failing input as escaped hex bytes whose output still contains `sk-ant-`.
Kani does not fit the budget of `redact`; a bounded exhaustive test checks it (FR-007).

## Scenario 5: the replay histories are paths of the model (US2)

```bash
task verify:history
```

Expected: each committed history in `services/agent-runtime/tests/replay/histories/` maps to an accepted model trace.

## Scenario 6: environment levels (FR-021, FR-022)

- dev (heavy): `task verify:runtime -- --context k3s-apps --environment dev`. It starts e2e runs, exports their histories, validates them, and runs the probes. Expected exit 0.
- prod (light): `task verify:probe -- --context <ctx> --environment prod`. It only reads the invariant counts and the dependency health. Expected exit 0. It finishes in under 1 minute.
- `task verify:runtime -- --context <ctx> --environment prod` exits 3 and runs nothing (no `kubectl` call).

## Scenario 7: promotion gates (FR-023)

- A CI run with a failed `verify` job publishes no `image-digests`.
- `tools/promote.sh prod` refuses if no `verify-weekly` run on `main` passed in the last 7 days.
  Test offline: `task promote` (fake `gh`).
