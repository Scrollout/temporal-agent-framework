# Contract: Verification commands

**Feature**: [../spec.md](../spec.md) | **Data model**: [../data-model.md](../data-model.md)

All commands are Task tasks in `tools/verification/Taskfile.yml`, included in the root `Taskfile.yml` as `verify`.
CI calls the same tasks (AGENTS.md: edit the Taskfile, not `ci.yml`).

## Commands

| Command | Level (FR-021) | Runs | Needs |
| --- | --- | --- | --- |
| `task verify` | local | `verify:ci` | Node 24, JDK, Rust, Docker (PostgreSQL), Kani |
| `task verify:ci` | PR | `coverage`, `model`, `mutants`, `kani`, `conformance`, `history` at profile `pr` | same |
| `task verify:full` | weekly | the same at profile `full`, plus `code-mutants` | same |
| `task verify:coverage` | PR | checks `properties.yaml` (each property has a check, a mutant, and a level) | Python 3 |
| `task verify:model PROFILE=pr` | PR | Quint safety (Apalache) and liveness (TLC) on all models | Quint, JDK |
| `task verify:mutants` | PR | each model mutant and each Kani mutant must fail its check | Quint, JDK, Kani |
| `task verify:kani PROFILE=pr` | PR | all Kani harnesses in `libs/telemetry`, `services/agent-runtime`, `services/credential-broker` | Kani |
| `task verify:conformance PROFILE=pr` | PR | `task <slice>:conformance` for control-api, credential-broker, agent-runtime | Quint, Docker, Temporal test server |
| `task verify:history DIR=<path>` | PR, dev, test | history trace validation; default `DIR` = the committed replay histories | Quint, Python 3 |
| `task verify:code-mutants` | weekly | `cargo-mutants` on the covered files, with the conformance tests | cargo-mutants |
| `task verify:probe -- --context <ctx> --environment <env>` | dev, test, prod | reads `GET /internal/v1/invariants` of each service | kubectl |
| `task verify:runtime -- --context <ctx> --environment <env>` | dev, test | `probe`, e2e runs with history export, `history`, cross-slice token check; refuses `prod` | kubectl, temporal CLI |

Each slice also has `task <slice>:conformance` and `task <slice>:kani` in its own Taskfile, so the slice runs on its own (IX).

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | All checks passed within their bounds and budgets. |
| 1 | A property failed, a mutant survived, a conformance step differed, or a probe count is above 0. |
| 2 | A check exceeded its time budget (FR-013). |
| 3 | Usage or environment error, e.g. a missing tool, a wrong version, or `verify:runtime` with `--environment prod`. |

## Output

- One line per check on stdout: `<check-id> <pass|fail|timeout> <duration> <bounds> seed=<seed>`.
- On a failure, the readable counterexample follows (FR-004). Format: [../data-model.md](../data-model.md), "Counterexample".
- One JSON file per check in `tools/verification/results/` (git-ignored). CI uploads the directory as an artifact.
- No output contains a credential or a token. The history checker fails on `rtk_` or `sk-ant-` in an input file, as the replay harness does.

## Reproducibility (FR-014)

- `QUINT_SEED=<n>` sets the simulation seed. Each result records its seed.
- Tool versions come from the pins in `.github/workflows/ci.yml`. `task verify` exits 3 on a different version.
