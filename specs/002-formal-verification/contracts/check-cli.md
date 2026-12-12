# Contract: Verification commands

**Feature**: [../spec.md](../spec.md) | **Data model**: [../data-model.md](../data-model.md)

All commands are Task tasks in `tools/verification/Taskfile.yml`, included in the root `Taskfile.yml` as `verify`.
CI calls the same tasks (AGENTS.md: edit the Taskfile, not `ci.yml`).

## Commands

| Command | Level (FR-021) | Runs | Needs |
| --- | --- | --- | --- |
| `task verify` | local | `verify:ci` | Node 24, JDK, Rust, Docker (PostgreSQL), Kani |
| `task verify:ci` | PR | `coverage`, `model`, `mutants`, `kani`, `exhaustive`, `conformance`, `history` at profile `pr`; in parts `ci-tools`, `ci-models`, `ci-kani`, `ci-kani-mutants-casing-run-id-blank`, `ci-kani-mutants-run-id-length`, `ci-kani-mutants-header-empty-token`, `ci-kani-mutants-token-text-last-byte`, `ci-exhaustive`, `ci-conformance-control-api`, `ci-conformance-credential-broker`, `ci-conformance-agent-runtime`, `ci-code-defects-control-api`, `ci-code-defects-credential-broker`, `ci-code-defects-agent-runtime`, `ci-release-clean-control-api`, `ci-release-clean-agent-runtime`, `ci-release-clean-credential-broker`, `ci-release-clean-cli` (CI runs each part as a parallel job, SC-004) | same |
| `task verify:full` | weekly | the same at profile `full`, plus `code-mutants`; in parts `full-<part>` (CI runs each part as a parallel job of at most 2 h, SC-004; locally the parts run in sequence, with no total limit) | same |
| `task verify:full-<part>` | weekly | one weekly part at profile `full`, under its `part_budget` (bounds.yaml): `models`, `kani`, `exhaustive`, `conformance-<slice>`, `code-defects`, `code-mutants-<slice>` | same |
| `task verify:coverage` | PR | checks `properties.yaml` (each property has a check, a mutant, and a level) | Python 3 |
| `task verify:model PROFILE=pr` | PR | Quint safety and liveness with TLC (Apalache too slow; research R1) on all models | Quint, JDK |
| `task verify:mutants` | PR | each model mutant, each Kani mutant, and each mutant of the bounded exhaustive tests must fail its check | Quint, JDK, Kani, Rust |
| `task verify:kani PROFILE=pr` | PR | all Kani harnesses in `libs/telemetry`, `services/agent-runtime`, `services/credential-broker` | Kani |
| `task verify:exhaustive PROFILE=pr` | PR | the bounded exhaustive tests where Kani does not fit (FR-007): `redact`, `sanitize_reason`, `format_token` | Rust |
| `task verify:conformance PROFILE=pr` | PR | `task <slice>:conformance` for control-api, credential-broker, agent-runtime; `SLICE=<slice>`: one slice | Quint, Docker, Temporal test server |
| `task verify:history DIR=<path>` | PR, dev, test | history trace validation; default `DIR` = the committed replay histories | Quint, Python 3 |
| `task verify:code-mutants` | weekly | `cargo-mutants` on the covered files, with the conformance tests; `SLICE=<slice>`: one slice | cargo-mutants |
| `task verify:probe -- --context <ctx> --environment <env>` | dev, test, prod | reads `GET /internal/v1/invariants` and `GET /internal/v1/health` of each service | kubectl |
| `task verify:runtime -- --context <ctx> --environment <env>` | dev, test | `probe`, e2e runs with history export, `history`, cross-slice token check; refuses `prod`; ≤ 15 min in dev | kubectl, temporal CLI |
| `task verify:test` | local, PR | runs `pytest tools/verification/tests` (the Python tools) | Python 3 |
| `task verify:code-defects` | PR | applies each seeded code defect from `tools/verification/code-mutants/` in a temporary worktree; each must fail its conformance driver (SC-003) | Quint, Docker, Temporal test server |
| `task verify:release-clean` | PR | proves that no release build contains a seeded defect (FR-015a) | Rust |
| `task verify:setup` | local, PR, weekly | fetches and checks each pinned tool (SHA-256), so the checks run offline (FR-016) | network, once |

Each slice also has `task <slice>:conformance` and `task <slice>:kani` in its own Taskfile, so the slice runs on its own (IX).

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | All checks passed within their bounds and budgets. |
| 1 | A property failed, a mutant survived, a conformance step differed, or a probe count is above 0. |
| 2 | A check exceeded its time budget (FR-013). This is an environment result, reported apart from property results (FR-014). |
| 3 | Usage or environment error, e.g. a missing tool, a wrong version, or `verify:runtime` with `--environment prod`. |

## Output

- One line per check on stdout: `<check-id> <pass|fail|timeout> <duration> <bounds> seed=<seed>`.
- `<bounds>` states the bounds actually checked (FR-012a). If a check applies other constants than the profile, it shows each part, e.g. `pr:proof{runs=1,...}+simulation{runs=3,...}`. The JSON result records them in `applied_bounds`, and each proof bound below the profile in `below_profile`.
- On a failure, the readable counterexample follows (FR-004). Format: [../data-model.md](../data-model.md), "Counterexample".
- One JSON file per check in `tools/verification/results/` (git-ignored). CI uploads the directory as an artifact (30 days).
- No output contains a credential or a token (FR-016a). Kani failing inputs are printed as escaped hex bytes. The history checker fails on `rtk_` or `sk-ant-` in an input file, as the replay harness does.
- `verify:runtime` writes exported histories only to a temporary directory on its runner and deletes it at the end. Only the results leave the runner (FR-022a).
- A level that cannot run (environment undeployed, runner offline) writes the result `not_run` with the reason, and exits 3.

## Reproducibility (FR-014)

- `QUINT_SEED=<n>` sets the simulation seed. Each result records its seed.
- Tool versions and SHA-256 checksums come from the pins in `.github/workflows/ci.yml`. `task verify` exits 3 on a different version.
- Conformance tests use controlled time (the time skipping of the Temporal test server) and serial database access. A differing step is run again with the same seed before it is reported. There are no retries.
- A seeded defect that no longer applies (the mutant module does not type-check, or the `cfg` variant does not compile) fails `verify:mutants`.
