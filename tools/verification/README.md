# Formal verification tools

Root tool of spec 002 (`specs/002-formal-verification/`).
It checks the formal properties of the framework: Quint models, model-based conformance, and Kani proofs.
It depends on the slices. No slice depends on it (constitution IX).

Commands: `task --list | grep verify:`. Contract: `specs/002-formal-verification/contracts/check-cli.md`.

## Setup

1. Run `task verify:setup`. It needs the network once.
2. The script reads each pin from the `env` block of `.github/workflows/ci.yml`.
3. It checks the SHA-256 of each download.
   On a mismatch it exits 3 and installs nothing.
4. It installs into `${VERIFY_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/temporal-verify}`, outside the checkout.
5. After setup, the checks run offline (FR-016).

| Tool | Pin in `ci.yml` | Use |
| --- | --- | --- |
| Quint (standalone binary) | `QUINT_VERSION`, `QUINT_SHA256` | models, simulation, `quint verify` |
| Quint Rust evaluator | `QUINT_EVALUATOR_VERSION`, `QUINT_EVALUATOR_SHA256` | `quint run`, `quint test` |
| Apalache | `APALACHE_VERSION`, `APALACHE_SHA256` | safety properties; its `apalache.jar` also runs TLC for liveness |
| Eclipse Temurin JDK | `JDK_VERSION`, `JDK_SHA256` | runs Apalache and TLC |
| Kani | `KANI_VERSION`, `KANI_SHA256` | function proofs (`cargo kani`) |
| cargo-mutants | `CARGO_MUTANTS_VERSION`, `CARGO_MUTANTS_SHA256` | weekly code mutation |
| `quint-connect`, `itf` crates | `QUINT_CONNECT_VERSION`, `ITF_VERSION` | conformance drivers; each slice's `Cargo.lock` pins the checksum |
| PyYAML, pytest | `requirements.txt` | the Python tools and their tests |

Notes:

- Quint uses `QUINT_HOME` (set by the Taskfile) for Apalache and its evaluator. Setup puts the pinned copies there, so Quint downloads nothing.
- Kani setup installs its pinned Rust nightly with rustup, in `~/.rustup`. All other files stay in the cache.
- `setup.sh check` exits 3 if an installed tool differs from its pin. It needs no network.
- `eval "$(tools/verification/setup.sh env)"` puts the tools on `PATH` in a shell.
- `VERIFY_TOOLS="python quint"` installs a subset.

## Files

| Path | Content |
| --- | --- |
| `properties.yaml` | The coverage list (FR-010): the checks and the properties of data-model.md. |
| `bounds.yaml` | Bound profiles `pr` and `full`, and the time budget of each check (FR-012a, FR-013). |
| `coverage.py` | `task verify:coverage`. |
| `run_check.py` | Runs one check: budget, seed, result file, exit code. |
| `secret_guard.py` | Fails on `rtk_` or `sk-ant-` in a result, trace, or input file (`task verify:secret-guard`). Prints bytes as escaped hex (FR-016a). |
| `setup.sh` | `task verify:setup`. |
| `tests/` | pytest tests of the Python tools: `task verify:test`. |
| `results/` | One JSON file and one log per check. Git ignores it. CI uploads it as `verification-results` (30 days). |

## Verification levels

This table is the single source of the levels (FR-021).
`coverage.py` reads it.
The check kinds of each column are in backticks in its header.

- A cell with `—`, `no`, or `inherited` gives no check of that kind to the level.
- Each other cell gives the check kinds of its column to the level.
- `inherited`: the level runs no proof. It trusts the proofs of the commit of its image digest (FR-023).
- A property may name a level only if the table gives the kind of one of its checks to that level.

<!-- levels-table:start -->
| Level | Proofs (`model_safety`, `model_liveness`, `function_proof`) | Mutants (`mutation`) | Conformance (`conformance`) | History validation (`history_trace`) | Invariant probes (`invariant_probe`) | Dependency health (`dependency_health`) | Synthetic runs |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `local` | PR bounds | model + Kani | yes | committed histories | — | — | — |
| `pr` | PR bounds | model + Kani | yes (≥ 1,000 traces) | committed histories | — | — | — |
| `weekly` | full bounds | model + Kani + code (cargo-mutants) | yes (≥ 10,000 traces) | committed histories | — | — | — |
| `dev` | inherited (digest → commit) | — | — | exported e2e histories | yes | yes | yes (e2e, mock model) |
| `test` | inherited | — | — | exported eval histories | yes | yes | yes (existing evals gate) |
| `prod` | inherited + weekly gate on promotion | — | — | — | **yes, light only** | yes | **no** |
<!-- levels-table:end -->

Rationale: `specs/002-formal-verification/research.md`, R7.
prod runs light, read-only checks only: invariant probes (counts per property) and dependency health.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | All checks passed within their bounds and budgets. |
| 1 | A property failed, a mutant survived, a conformance step differed, or a probe count is above 0. |
| 2 | A check exceeded its time budget. This is an environment result, apart from property results. |
| 3 | Usage or environment error, e.g. a missing tool or a wrong version. |

Task reports each failed command as exit 201. Run `task -x verify:<name>` to get the exit code of the check.

## Run one check

Each check task calls `run_check.py`, e.g.:

```sh
python3 run_check.py --id quint-safety-run-store --kind model_safety \
  --task "task verify:model" --profile pr -- quint verify --invariant inv model.qnt
```

- Output: one line `<check-id> <status> <duration> <bounds> seed=<seed>`.
  On a failure, the check output follows.
- Result: `results/<check-id>.json` and `results/<check-id>.log`.
- Seed: `--seed`, else `QUINT_SEED`, else random. The check gets it as `QUINT_SEED`. The result records it.
- Budget: `--budget`, else `bounds.yaml` (`time_budget.<check-id>`, else `time_budget.default`). Profile `runtime` needs `--budget`.
- The check gets `VERIFY_PROFILE` and `VERIFY_BOUNDS` (JSON of the bound profile).
- The check gets `$VERIFY_BIN` (the cache `bin/` of setup) first on its `PATH`. Task ignores `PATH` in `env:`, so the Taskfile sets `VERIFY_BIN`.
- If the check output has `rtk_` or `sk-ant-`: the result is `fail`, and the log is deleted.
- If a check exits 3, or its command is missing: the result is `not_run` with a reason, exit 3.
- `--not-run "<reason>"` writes a `not_run` result without a command, e.g. for an undeployed environment.

## Coverage: current state

All 19 properties have status `not_covered`, so `task verify:coverage` fails (test-first, T008).
User Stories 1 to 3 add checks and mutants, and set each status.
Until then, `task verify:ci` reports the coverage result but does not fail on it.
The last story removes this exception (see the comment in `Taskfile.yml`).
