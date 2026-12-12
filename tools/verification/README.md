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
| Temporal CLI | `TEMPORAL_CLI_VERSION`, `TEMPORAL_CLI_SHA256` | dev server of the agent-runtime conformance test (T082) |
| PostgreSQL image | `POSTGRES_DIGEST` (index digest); tag from `deploy/environments/base/kustomization.yaml` | database of the control-api and credential-broker conformance tests (T082) |
| PyYAML, pytest | `requirements.txt` | the Python tools and their tests |
| Rust crates of each slice (tool `crates`) | each slice's `Cargo.lock` | `cargo fetch --locked` per slice; the checks build offline (T100) |

Notes:

- Quint uses `QUINT_HOME` (set by the Taskfile) for Apalache and its evaluator. Setup puts the pinned copies there, so Quint downloads nothing.
- Kani setup installs its pinned Rust nightly with rustup, in `~/.rustup`. All other files stay in the cache.
- `setup.sh check` exits 3 if an installed tool differs from its pin. It needs no network.
- `eval "$(tools/verification/setup.sh env)"` puts the tools on `PATH` in a shell.
- `VERIFY_TOOLS="python quint"` installs a subset.
- `postgres` needs Docker. Setup pulls `postgres@<POSTGRES_DIGEST>` and checks that its `PG_VERSION` is the pinned tag.
  Then it tags the image `postgres:<tag>`, the name that `tools/with-postgres.sh` runs. Docker then pulls nothing.
  `setup.sh check` also checks that the local `postgres:<tag>` still has the pinned digest.
- The Taskfile sets `AGENT_RUNTIME_TEST_TEMPORAL` to the cached Temporal CLI. The agent-runtime tests then download nothing.
- Each check runs `setup.sh check` on its pinned tools first (T112, FR-014), e.g. `verify:model` on `jdk quint apalache`.
  `verify:kani` checks `kani crates`; `verify:conformance` checks `quint crates` and the tool of its slice.
  If a tool is missing or differs from its pin: exit 3 (`not_run`).
- `crates` (T100, FR-016): setup runs `cargo fetch --locked` in each Rust slice. Its version is a hash of the lockfiles.
  `setup.sh check` runs `cargo fetch --locked --offline` per slice. A changed `Cargo.lock` needs `task verify:setup`.
- `run_check.py` sets `CARGO_NET_OFFLINE=true` for each check (not the Taskfile env, which Task merges into the root tasks). Only `task verify:setup` sets it to `false`.

## Files

| Path | Content |
| --- | --- |
| `properties.yaml` | The coverage list (FR-010): the checks and the properties of data-model.md. |
| `bounds.yaml` | Bound profiles `pr` and `full`, and the time and memory budget of each check (FR-012a, FR-013). |
| `coverage.py` | `task verify:coverage`. |
| `run_check.py` | Runs one check: time and memory budget, seed, result file, exit code. |
| `model_check.py` | Runs one Quint model check (`task verify:model`); `model_check.py list` prints the checks (User Story 1). |
| `counterexample.py` | Prints a counterexample as a table of steps: action, component, changed variables (FR-004). |
| `mutants.py` | Runs the model mutants of `mutants/P-*/` (`task verify:mutants`). |
| `mutants/P-<property>/*.qnt` | One model mutant per file: a seeded defect that the check of its property must find (FR-015). |
| `protocol/run_lifecycle.qnt` | The protocol model: the three component models together (User Story 1). |
| `secret_guard.py` | Fails on `rtk_` or `sk-ant-` in a result, trace, or input file (`task verify:secret-guard`). Prints bytes as escaped hex (FR-016a). |
| `setup.sh` | `task verify:setup`. |
| `kani.yaml` | The Kani checks: slice, input bound key, harnesses, unwind limits (User Story 3). |
| `kani_check.py` | Runs the harnesses of one Kani check, or the Kani mutants (`task verify:kani`, `task verify:mutants`). |
| `mutants/kani.yaml` | The Kani mutants: `#[cfg(kani_mutant = "<id>")]` variants and the harness each must fail (FR-015). |
| `release_clean.sh` | `task verify:release-clean`: no release binary holds a mutant name or a harness name (FR-015a). `--only <slice>`: one release build (PR part `ci-release-clean-<slice>`). The CI job `image` also runs it on the binaries copied out of each built Rust image, before the digest artifact (T097). |
| `tests/` | pytest tests of the Python tools: `task verify:test`. |
| `exhaustive.yaml` | The bounded exhaustive tests: slice, test, bound key, alphabet (spec FR-007). |
| `exhaustive_check.py` | Runs one bounded exhaustive test, or their mutants (`task verify:exhaustive`, `task verify:mutants`). |
| `mutants/exhaustive.yaml` | The mutants of the bounded exhaustive tests: `#[cfg(kani_mutant = "<id>")]` variants (FR-015). |
| `history_trace.py` | `task verify:history DIR=<path>`: each Temporal history must be a path of `run_workflow.qnt` (User Story 2). |
| `code_defects.py` | `task verify:code-defects`: applies each seeded code defect, then runs the conformance test of its slice. `--only <slice>`: the defects of one slice (PR part `ci-code-defects-<slice>`). |
| `code-mutants/<slice>/*.patch` | One seeded code defect per file; its conformance driver must fail (SC-003). |
| `code_mutants.py` | `task verify:code-mutants` (weekly): cargo-mutants on the Rust code files, with the conformance tests. |
| `mutants/code.yaml` | The code mutant scope per slice, the excluded files, and the allowed survivors, each with a reason. |
| `runtime.py` | `task verify:probe` and `task verify:runtime`: the runtime checks of dev, test, and prod (FR-022, FR-022a). |
| `results/` | One JSON file and one log per check. Git ignores it. CI uploads it as `verification-results-<part>` (30 days), one per job of `verify`. |

## Verification levels

This table is the single source of the levels (FR-021).
`coverage.py` reads it.
The check kinds of each column are in backticks in its header.

- A cell with `—`, `no`, or `inherited` gives no check of that kind to the level.
- Each other cell gives the check kinds of its column to the level.
- `inherited`: the level runs no proof. It trusts the proofs of the commit of its image digest (FR-023).
- A property may name a level only if the table gives the kind of one of its checks to that level.

<!-- levels-table:start -->
| Level | Proofs (`model_safety`, `model_liveness`, `function_proof`, `bounded_test`) | Mutants (`mutation`) | Conformance (`conformance`) | History validation (`history_trace`) | Invariant probes (`invariant_probe`) | Dependency health (`dependency_health`) | Synthetic runs |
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
| 2 | A check exceeded its time budget or its memory budget. This is an environment result, apart from property results. |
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
- Memory: `--memory`, else `bounds.yaml` (`memory_budget.<check-id>`, else `memory_budget.default`). See "Memory budget".
- The check gets `VERIFY_PROFILE` and `VERIFY_BOUNDS` (JSON of the bound profile).
- Applied bounds (FR-012a, T076): a check that applies other constants than the profile writes them to `$VERIFY_APPLIED`.
  `model_check.py` does: one part per TLC proof, legacy variant, or random search.
  The result records them in `applied_bounds`, and each proof bound below the profile in `below_profile`.
  The `<bounds>` field of the line then shows each part, e.g. `pr:proof{runs=1,...}+simulation{runs=3,...}`.
- The check gets `$VERIFY_BIN` (the cache `bin/` of setup) first on its `PATH`. Task ignores `PATH` in `env:`, so the Taskfile sets `VERIFY_BIN`.
- If the check output has `rtk_` or `sk-ant-`: the result is `fail`, and the log is deleted.
- If a check exits 3, or its command is missing: the result is `not_run` with a reason, exit 3.
- `--not-run "<reason>"` writes a `not_run` result without a command, e.g. for an undeployed environment.

## Memory budget

Each check has a memory budget: `pr` 4 GiB, `full` 6 GiB, unless `memory_budget.<check-id>` gives another value.

- `run_check.py` sums the resident memory (RSS) of all processes of the check session every 0.1 s.
- If the sum exceeds the budget: it kills the session. The result is `timeout` with `limit: memory`, exit 2.
- A time budget result has `limit: time`. The result records `peak_memory_bytes` and `memory_budget_bytes`.
- If the available memory is below the budget: the check does not start (`not_run`, exit 3).
- If the output ends with an allocation failure (e.g. `OutOfMemoryError`, `std::bad_alloc`): the result is a memory result.
- The watchdog needs no cgroup. Subprocesses (Quint, the JVM, CBMC) count too.

Rules for the tools:

- Do not use `RLIMIT_AS` for Quint or the JVM. Node and the JVM reserve far more address space than they use.
  Measured 2026-12-11: Quint does not start below 64 GiB of address space.
- `--rlimit-as` sets `RLIMIT_AS` to the budget. Use it only for native tools, e.g. CBMC.
- The Taskfile sets `_JAVA_OPTIONS` to `-Xmx3g -Xss16m -XX:MaxMetaspaceSize=512m -XX:ReservedCodeCacheSize=128m`.
  Quint starts TLC with `-Xmx8G` and Apalache with `-Xmx4096m` on the command line.
  The command line overrides `JAVA_TOOL_OPTIONS`; `_JAVA_OPTIONS` overrides the command line.
  Effect, `quint-safety-run-lifecycle`: peak 4.2 GiB without the cap, 2.7 GiB with it.
- The Taskfile sets `CARGO_BUILD_JOBS=4`. Each rustc job can use more than 1 GiB.
- Run one heavy check at a time. Each task runs its checks one after the other.

## Model checks (User Story 1)

`task verify:model PROFILE=pr` runs each Quint model check through `run_check.py`. `model_check.py list` prints them.

- Models: `services/control-api/verification/run_store.qnt`, `services/credential-broker/verification/run_tokens.qnt`,
  `services/agent-runtime/verification/run_workflow.qnt`, and the protocol model `protocol/run_lifecycle.qnt`.
- Each model header states the platform assumptions, the fairness, and the scaled constants (FR-009).
- Engine: TLC through `quint verify --backend tlc`. TLC searches all states of the bounded model.
  Apalache (the Quint default) is bounded by a step count, and was too slow:
  run_store, 3 runs, 8 steps took 164 s (2026-12-11).
- `model_check.py` writes a wrapper module with the constants to `results/gen/`, then runs TLC on it.
- Reductions (each reason is in the model header):
  - Per-run properties are checked with 1 run. Runs share no row, token, or workflow.
  - P-LIMIT-01 has its own step (`stepLimit`) at the profile runs and run limit, with 2 owners.
  - Tokens and audit are separate checks (`stepTokens`, `stepAudit`).
  - Protocol safety: a full search at 1 run, and a random search (`quint run`) at the profile runs.
    The random search is not a proof (2,000 traces of 60 steps at `pr`; 10,000 of 120 at `full`).
    So the proof is below the FR-012a run bound (3 at `pr`, 6 at `full`). The result records it in `below_profile`.
    Measured 2026-12-12 (T076): 1 run 485,395 states in 13 s; 2 runs over 6.8 million states, not ended in 240 s.
  - Liveness: 1 run, no output chunks. Weak fairness on the system steps; user stops and worker restarts are not forced.
- Counterexample: on a violation, the check prints a table of steps (action, component, changed variables).
  It writes the trace as ITF to `results/<check-id>.itf.json`. Run `counterexample.py <file>` to print it again.
- Mutants: each file in `mutants/P-<property>/` has a header with `property`, `check`, `model`, `overrides`, `step`.
  It imports the model, replaces one action, and re-exports the property.
  `task verify:mutants` runs each one through its check. The check must fail. If a mutant no longer
  type-checks, or its action is gone: it no longer applies, and the task fails (exit 1).

## Kani proofs (User Story 3)

- `task verify:kani PROFILE=pr` runs each check of `kani.yaml` through `run_check.py`.
- The input bound comes from `bounds.yaml` (`kani_input_bytes`). Each harness gets it at build time as `KANI_INPUT_BYTES_<KEY>`.
- Each slice also has `task <slice>:kani`. It runs its harnesses at the `pr` bounds, with no verification tool (constitution IX).
- A failing input is printed as escaped hex bytes (`\xNN`), never as raw text (FR-016a). The concrete playback test is not printed.
- `task verify:mutants` builds each Kani mutant with `--cfg kani_mutant="<id>"` in `<slice>/target/kani-mutants/<id>`. Its harness must fail.
- If a mutant no longer compiles: it no longer applies, and the task fails (exit 1).
- Each check runs one harness at a time, with `--rlimit-as` at the memory budget (CBMC is native).
- Stubs: the harnesses may replace `core::slice::memchr::memchr` with a plain loop (`-Z stubbing`). A harness proves that both agree.

Blocked checks (`kani.yaml` `blocked`, measured 2026-12-11 with Kani 0.68.0):

| Check | Property | Result |
| --- | --- | --- |
| `kani-redact` | P-FN-01 | Over 4 GiB or 8 min at a 1-byte input. The scanner loops nest, and each unwinds to the limit. |
| `kani-sanitize-reason` | P-FN-02 | Over 5 min at a 1-byte input (`split_whitespace`, `join`, `format!`). |
| `kani-token-format` | P-FN-03 (token format) | Over 5 min with 3 symbolic bytes (base64 engine). |

- A blocked check does not run. `task verify:kani` leaves it out.
- A bounded exhaustive test replaces it (`kani.yaml` `replaced_by`; see "Bounded exhaustive tests").
- `proptest` and the fuzz target of `redact` (`libs/telemetry/fuzz/`) still sample these functions. Sampling is not a proof.

## Bounded exhaustive tests (spec FR-007)

Kani does not fit the budget of `redact`, `sanitize_reason`, and `format_token`, even at a 1-byte input.
A plain Rust unit test in each slice checks the property of the Kani harness instead.

- The test enumerates every input up to a length over a small alphabet (`exhaustive.yaml`).
- The alphabet: the characters of the markers, one other letter, a digit, a space, a non-ASCII character, and each marker as one symbol.
- Bound: `bounds.yaml` `exhaustive_length` (symbols; `token_format`: random bytes that take every value). `full` is larger than `pr`.
- `task verify:exhaustive PROFILE=pr` runs each test through `run_check.py` (kind `bounded_test`). The test reads its bound as `EXHAUSTIVE_LENGTH_<KEY>`.
- Without the variable, `cargo test` in the slice runs the test at the `pr` bound (constitution IX).
- The property status is `bounded`, not `proved`: the test covers only the inputs over its alphabet.
- A failing input is printed as escaped hex bytes, never as raw text (FR-016a).
- Mutants: `mutants/exhaustive.yaml`. `exhaustive_check.py` builds the unit test binary with
  `cargo rustc --lib --profile test -- --cfg kani_mutant="<id>"`. Only the slice crate gets the cfg; the dependencies stay cached.
  The test must fail with a failed assertion (mutant killed). A mutant that no longer compiles fails the task.

## Runtime checks (dev, test, prod)

`runtime.py` runs `task verify:probe` and `task verify:runtime`. Contract: `contracts/invariant-probe.md`, `contracts/check-cli.md`.

- Both need `--context <ctx>` and `--environment <env>`. The current kube context is never used.
- The Service must belong to the ArgoCD Application `<service>-<env>` (label or tracking annotation). Else: `not_run`, exit 3.
  dev and prod share the namespaces on k3s-apps: this stops a prod probe from reading dev.
- `verify:probe`: `kubectl port-forward` to port 8081 of control-api and credential-broker. It reads `/internal/v1/invariants` and `/internal/v1/health`.
  Checks `probe-<service>` (`invariant_probe`) and `health-<service>` (`dependency_health`). Under 1 minute (SC-008).
  A `503` with `no_probe_yet` gives `not_run`; `database_unavailable`, `permission_denied`, or `stale` gives `fail`.
- `verify:runtime`: dev and test only; it refuses prod before any `kubectl` call. Under 15 minutes.
  - dev: runs `tools/e2e/us1_start_stream.sh` (it writes its run ids to `E2E_RUN_IDS_FILE`).
  - test: `--run-ids-file` is required: the runs of the evals gate (`evals.py measure --run-ids-out`). No runs of its own.
  - Exports each history with `temporal workflow show` in `deploy/temporal-admintools` to a temporary directory.
    It waits up to 120 s for each run to end. A history with `rtk_` or `sk-ant-` is not kept (`fail`).
  - Checks `history-export`, `history-trace-runtime` (`task verify:history DIR=<dir>`), and `token-revoked`
    (each ended run that scheduled `issueRunToken` has a completed `revokeRunToken`, P-WF-01). All of kind `history_trace`.
  - Deletes the directory at the end. Only the result files leave the runner (FR-022a). CI uploads only `results/*.json`.

## Conformance (User Story 2)

`task verify:conformance PROFILE=pr` runs `task conformance` of each slice through `run_check.py`.

- Each slice test (`tests/conformance/`) replays `conformance_traces` Quint traces (`quint run --mbt`) against the code.
  The wrapper module `verification/<model>_mbt.qnt` sets the constants.
- control-api and credential-broker: a throwaway PostgreSQL (`tools/with-postgres.sh`, Docker, the image of setup).
  - control-api: `RunStore`, and the reconciler (`reconcile_once`) with a fake Temporal side (T079).
  - credential-broker: the token SQL, and the model proxy router with a fake upstream and a canary credential (T079).
    At the forward, the audit record must be `pending` (P-AUDIT-01).
    A failed pending insert must give `503` and no upstream call.
    Steps `tick` and `sweep` (T095, P-AUDIT-03): `tick` ages the pending records by 60 s; `sweep` runs the real
    sweep (`sweep::end_stale`) with the model's sweep age plus half a tick.
- agent-runtime: the real `RunWorkflow` on the Temporal CLI dev server of setup, with scripted fake activities,
  `stop` signals, and one worker restart per batch. No cluster and no model call.
  - Real time, no time-skipping server (T103): the pinned SDK has none, and no compared value depends on time.
    Reasons and evidence (3 seeds, 3,000 traces, no difference): header of `tests/conformance/run_workflow.rs`.
  - Gap (T102): the real activities (`internal/activities/`) do not run in the driver. Reasons: notes of P-WF-01 and
    P-WF-03 in `properties.yaml`. The integration tests run them against fakes.
- Names (T080, US2 scenario 3): each driver maps each code state and event to a model name (`CODE_TO_MODEL`).
  Examples: run states, store outcomes, audit outcomes, proxy statuses, scheduled activities, signals.
  A name without a model name fails the step and names it, e.g. `` unknown code state or event `activity::notifyOwner` ``.
  A unit test per driver checks the table against the model; `cargo test` runs it without Quint.
- On a difference: the test prints `FAIL seed=<seed> trace=<n>`, the steps, and both states.
  It runs the same trace again before the report. Run it again: `QUINT_SEED=<seed> task conformance` in the slice.
- Batches (control-api, credential-broker): the test asks Quint for at most `CONFORMANCE_QUINT_BATCH` (1,000) traces per call.
  Reason: `quint run` holds all traces of a call in its JavaScript heap (about 1 MiB per run store trace).
  Weekly run 48971489454: at 10,000 traces in one call, both tests ran out of the Node heap (about 4 GiB) before trace 0.
  Batch 0 uses the seed itself; batch k a seed derived from it. The report names the batch and its seed.
  The bounds did not change: the same model constants, 10,000 traces at `full`.
  Before, 2026-12-12 local: mbt-run-store at full ran out of the heap after 129 s (peak 5.8 GiB), as on the runner.
  After (task verify:full-conformance-<slice>, local, 8 cores, WSL): mbt-run-store 2,169 s, peak 1.5 GiB;
  mbt-run-tokens 1,924 s, peak 0.9 GiB (new budget 38 min, bounds.yaml). On the runner, the pr checks of 1,000
  traces took 223 s (mbt-run-store) and 129 s (mbt-run-tokens) with the cold build; locally 262 s and 187 s warm.
- `task verify:code-defects`: each patch in `code-mutants/` must make its slice test fail.

## Weekly run (verify:full)

`task verify:full` runs each weekly part at profile `full`, one after the other. The parts include `verify:code-mutants`.
All parts in sequence take an estimated 160 to 185 min: above the 2 h limit of SC-004.
T081 added `code-mutants-credential-broker`: 636 s warm (2026-12-12).
So the 2 h limit applies to each part (one CI job), not to a local run of all parts.

| Part (`task verify:full-<part>`) | Tasks | `part_budget` | Job timeout |
| --- | --- | --- | --- |
| `models` | `test`, `coverage`, `model`, `history`, `model-mutants` | 60 min | 75 min |
| `kani` | `kani`, `kani-mutants` | 90 min | 105 min |
| `exhaustive` | `exhaustive`, `exhaustive-mutants` | 60 min | 75 min |
| `conformance-control-api` | `conformance SLICE=control-api` | 50 min | 65 min |
| `conformance-credential-broker` | `conformance SLICE=credential-broker` | 40 min | 55 min |
| `conformance-agent-runtime` | `conformance SLICE=agent-runtime` | 40 min | 55 min |
| `code-defects` | `code-defects` | 45 min | 60 min |
| `code-mutants-control-api` | `code-mutants SLICE=control-api` | 105 min | 120 min |
| `code-mutants-agent-runtime` | `code-mutants SLICE=agent-runtime` | 45 min | 60 min |
| `code-mutants-credential-broker` | `code-mutants SLICE=credential-broker` | 45 min | 60 min |

- `.github/workflows/verify-weekly.yml` runs each part as a parallel job on `main` each Monday, and on demand.
  On demand: `gh workflow run verify-weekly.yml --ref main`.
- The final job `verify-weekly` passes only if each part passed. `tools/promote.sh prod` needs it, at most 7 days old (FR-023).
- Budgets: `bounds.yaml` `full.part_budget`, each at most `time_budget.total` (2 h). The job timeout adds about 15 min for the setup.
- `tests/test_weekly_parts.py` checks that the Taskfile parts, the part budgets, and the workflow matrix match.
- Each task of a part runs on after a failure. The exit code is the worst result (1, else 2, else 3).
- If all checks of a part pass, but the part is above its `part_budget`: exit 2.
- The PR parts (`task verify:ci-<part>`, one CI job each) run the same way with `pr.part_budget`: 10 min each (T099, SC-004).
- `verify:full` runs the parts in sequence with the worst exit code. It has no total limit.
- Each job uploads only `results/*.json` (artifact `verification-weekly-<part>`), after the secret guard.

Code mutants (`task verify:code-mutants`; one slice: `SLICE=control-api`):

- `code_mutants.py` runs cargo-mutants per slice of `mutants/code.yaml`, one mutant at a time (`--jobs 1`).
- The test command is the conformance test of the slice, with `code_mutant_traces` traces (bounds.yaml).
- Each Rust file in a `code` list of `properties.yaml` must be mutated or excluded with a reason. Else: exit 3.
- Slices: control-api (`internal/store/mod.rs`, `internal/reconcile.rs`), agent-runtime (`internal/workflows/run.rs`),
  credential-broker (`internal/proxy/mod.rs`, the proxy steps of the conformance test; T081).
- **SQL exemption (T081, SC-003):** no code mutation of the SQL in `queries/` and `migrations/`.
  Reason: cargo-mutants mutates Rust only, and no pinned tool mutates SQL.
  The seeded code defects in `code-mutants/` change SQL rules instead, e.g. `credential-broker/consume-ignores-limit.patch`.
  `task verify:code-defects` checks each pull request and each week that the conformance tests kill them.
- If a mutant survives and no `allow` entry with a reason matches it: exit 1.
- Report: `results/code-mutants-report.json`; one slice: `results/code-mutants-report-<slice>.json`. Logs: `results/code-mutants-<slice>.log`.
- cargo-mutants copies the slice to `<verify cache>/code-mutants-tmp` (`CODE_MUTANTS_TMPDIR`), not `/tmp`.
  A tmpfs `/tmp` holds the build in memory. Measured 2026-12-11: the copy filled an 8 GiB tmpfs.
- Smoke run 2026-12-11 (control-api, 3 mutants, 100 traces): 207 s, peak 3.0 GiB.
  Cold baseline: 134 s build, 20 s test. Each mutant: 6 s build, then the test.
- T101 follow-up (2026-12-12, owner decision): the run store driver checks each count of the `ReconcileReport` of a pass.
  So the counter mutants (`+=` in `reconcile_once`) are examined; the exclusion in `mutants/code.yaml` is gone.
  Scoped run (`task verify:code-mutants SLICE=control-api` on `internal/reconcile.rs` only, full, 1,000 traces):
  19 mutants, 19 caught, 0 missed, 0 unviable; 1,092 s (18 min), peak 2.9 GiB. Before: 12 counter mutants survived.
- Weekly run 48971489454 (2026-12-12), survivors and fixes:
  - control-api, `internal/store/mod.rs`: `is_uuid` (→ `true`; `&&` → `||`) and `append_chunks` `inserted > 0`
    (→ `==`, `<`, `>=`). The run store driver now also appends to a malformed id (must be `NotFound`).
    It listens on the run channel: a stored chunk must wake the listeners, an append without a new chunk must not.
  - agent-runtime, `internal/workflows/run.rs`: `execute_options` `+` (→ `-`, `*`) and `RunWorkflow::state`
    (→ `Default::default()`). The workflow driver now checks the `state` query after the end, and the retry budget
    of each scheduled `executeInSandbox` (`EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES`).
  - Allowed (`mutants/code.yaml`, reason there): the match guard `stored.state != RunState::Running` → `true`.
    The `reportState` activity already drops a `running` answer, so the guard is equivalent with it.
  - Scoped runs (full, 1,000 traces; a copy of `mutants/code.yaml` with a narrow `examine`): the survivors, and the
    `false` guard mutant of agent-runtime.
    control-api 5 mutants, 5 caught, 632 s, peak 2.9 GiB; agent-runtime 5 mutants, 4 caught, 1 allowed, 804 s,
    peak 5.2 GiB (with the Temporal dev server). Before (weekly run, the same code): the 9 survivors above.

## Counterexample reading (SC-005, T071)

**Substitute, not a human measure.** No human maintainer was available. A fresh agent stood in for the reader.
SC-005 (a maintainer reads a counterexample within 15 minutes) is not measured.

- Date: 2026-12-11. One counterexample: `quint-safety-run-limit` (P-LIMIT-01), 9 steps, from one hidden seeded defect.
- Reader input: the check output, the ITF trace, the checked model (defect name and header removed), this README, the repository.
- Hidden from the reader: `mutants/`, `results/`, git history.
- Result: pass in 12 s (limit 15 min). The reader named the property, the first wrong step (step 2), and the defect: the start lock is missing (`lock_starts.sql`, `RunStore::start`).
- 2026-12-12 (T085): one counterexample per remaining model, each read by its own fresh agent, same rules:

| Model | Check | Property | Steps to first fault | Result | Time |
| --- | --- | --- | --- | --- | --- |
| run store | `quint-safety-run-limit` | P-LIMIT-01 | step 2 | pass: start lock missing (`lock_starts.sql`) | 12 s |
| run tokens | `quint-safety-run-tokens` | P-TOKEN-02 | step 3 | pass: revoked check missing in consume (`consume_run_token`, `revoked_at IS NULL`) | 14 s |
| run workflow | `quint-safety-run-workflow` | P-WF-02 | step 5 | pass: stop does not wait for the cancel (`run.rs`, `WaitCancellationCompleted`) | 18 s |
| protocol | `quint-safety-run-lifecycle` | P-REC-01 | step 5 | pass: second workflow start (`temporal.rs`, `RejectDuplicate`) | 17 s |

- Limit: agents, not people, and an agent reads faster than a person. The project owner chose agent readers (2026-12-12): no human reader is available.

## Quickstart results (T070)

Date: 2026-12-11. Scenarios of `specs/002-formal-verification/quickstart.md`, run on a developer machine.
Machine: WSL2, 8 cores, 15 GiB RAM. Docker local; no cluster, no credential. Cargo target caches warm.
Peak memory: `peak_memory_bytes` of `results/<check-id>.json` (the highest check of the step).

| Scenario | Command | Result | Time | Peak memory | Notes |
| --- | --- | --- | --- | --- | --- |
| 1 (US1, SC-001, SC-004, SC-006) | `task -x verify:ci` | pass, exit 0 | 1,410 s (23.5 min) in sequence | 3.9 GiB (`code-defects`) | All 22 checks `pass`. Coverage on 2026-12-11: 19 properties (13 `proved`, 4 `bounded`, 2 `conformance_checked`); now 21 (see Coverage: current state). Parts below. |
| 2 (US1, SC-002) | `task -x verify:mutants` | pass, exit 0 | 357 s | 3.2 GiB (`kani-mutants`) | Model 19 of 19, Kani 4 of 4, exhaustive 4 of 4 killed. |
| 2, counterexample | `model_check.py check quint-safety-run-store --mutant mutants/P-RUN-01/stop-overwrites-final.qnt --step step --property P-RUN-01` | pass, exit 1 (violation) | 6 s | — | 6 steps: start, `stopRead`, `setFinal` (`completed`), `stopWrite` (`completed` → `stopped`). |
| 3 (US2, SC-003) | `code_defects.py --only control-api/final-state-overwritten` | pass, `killed`, exit 0 | 45 s | — | Step `setFinalStep` `st: "stopped"`: model `failed`, observed `stopped`. Edit by hand: build fails (exit 101, no `.sqlx/` entry). |
| 4 (US3) | `task -x verify:exhaustive`, `sk-ant-` rule removed | pass, exit 1 | 8 s | — | `exhaustive-redact` fails; input `\x73\x6b\x2d\x61\x6e\x74\x2d`. The other two tests pass. Code restored. |
| 5 (US2) | `task -x verify:history` | pass, exit 0 | 21 s | 0.2 GiB | 16 of 16 committed histories accepted. |
| 6, dev runtime (SC-008) | `task verify:runtime -- --context k3s-apps --environment dev` | not run locally: needs the dev cluster | — | — | T055. Limit: 15 min. |
| 6, prod probe (SC-008) | `task verify:probe -- --context <ctx> --environment prod` | not run locally: needs a cluster with prod | — | — | T055. Limit: 1 min. |
| 6, prod refusal | `task -x verify:runtime -- --context k3s-apps --environment prod` | pass, exit 3 | < 1 s | — | Refused before any `kubectl` call. |
| 7, digest gate | CI run with a failed `verify` job | not run locally: needs a CI run | — | — | T055. In `ci.yml`, `image` needs `verify`; `image-digests` needs `image`. |
| 7, prod gate | `task -x promote` | pass, exit 0 | 2 s | — | Fake `gh`: each weekly gate case refused or promoted as expected. |
| Weekly (SC-004) | `task verify:full-<part>` | not run locally: hours | — | — | T055 (`verify-weekly.yml`). Limit: 2 h per part. |

`verify:ci` parts (SC-004). CI runs each part as a parallel job, so the PR wall time is the slowest part.

| Part | Checks | Time | Peak memory |
| --- | --- | --- | --- |
| `ci-tools` | pytest (209 tests), coverage | 64 s | — |
| `ci-models` | 8 model checks 153 s, history 21 s, model mutants 139 s | 313 s | 2.6 GiB |
| `ci-kani` | 3 Kani checks | 265 s | 2.2 GiB |
| `ci-kani-mutants-casing-run-id-blank` | Kani mutants `sensitive-field-case`, `run-id-no-trim` (cold) | 139 s | 1.4 GiB |
| `ci-kani-mutants-run-id-length` | Kani mutant `run-id-length` (cold) | 169 s | 2.0 GiB |
| `ci-kani-mutants-header-empty-token` | Kani mutant `header-empty-token` (cold) | 181 s | 3.2 GiB |
| `ci-kani-mutants-token-text-last-byte` | Kani mutant `token-text-last-byte` (cold) | 197 s | 3.2 GiB |
| `ci-exhaustive` | 3 exhaustive tests, their mutants | 24 s | 1.8 GiB |
| `ci-conformance` | `mbt-run-store` 184 s, `mbt-run-tokens` 103 s, `mbt-run-workflow` 107 s | 393 s | 2.9 GiB |
| `ci-code-defects-control-api` | seeded code defects `closed-workflow-not-ended`, `final-state-overwritten` (cold) | 272 s | 3.2 GiB |
| `ci-code-defects-credential-broker` | seeded code defects `consume-ignores-limit`, `forward-without-record`, `sweep-age-in-minutes` (cold) | 194 s | 1.4 GiB |
| `ci-code-defects-agent-runtime` | seeded code defect `skip-revoke-on-stop` (cold) | 224 s | 4.0 GiB |
| `ci-release-clean-control-api` | release build of `control-api` (cold) | 249 s | 2.9 GiB |
| `ci-release-clean-agent-runtime` | release build of `worker` (cold) | 334 s | 3.7 GiB |
| `ci-release-clean-credential-broker` | release build of `credential-broker` (cold) | 136 s | 1.4 GiB |
| `ci-release-clean-cli` | release build of `cli` (cold) | 69 s | 0.9 GiB |

- SC-004, PR level: the slowest part is `ci-conformance`, 393 s (6.6 min). Under 10 min.
- 2026-12-12 (owner decision): `ci-conformance` is now three parts, one CI job each: `ci-conformance-control-api`,
  `ci-conformance-credential-broker`, `ci-conformance-agent-runtime`. Each has the 10 min part budget, cold build included.
  The local times use warm Cargo caches. A CI job builds cold: T055 records the CI times.
- 2026-12-12 (CI run 48952063583): `ci-kani-mutants` hit its 480 s check budget after 4 of 5 mutants, and
  `ci-release-clean` hit 600 s in its third cold release build. Each is now split: one part per group of Kani
  mutants (`mutants/kani.yaml` `part`) and one part per release build (`release_clean.sh --only <slice>`).
  Each mutant still runs on each PR. The times above are cold: a fresh Kani mutant target and a fresh `CARGO_TARGET_DIR`.
- 2026-12-12 (CI run 48966676998): `ci-code-defects` hit its 600 s part budget after 5 of 6 seeded code defects.
  It is now one part per slice of `code-mutants/` (`code_defects.py --only <slice>`). Each defect still runs on each PR.
  The times above are cold: a fresh `target/code-defects` of the slice. At 1.6x on the runner: at most 435 s.
- SC-004, weekly level: not measured locally. CI times: "Measured times (T084)".
- SC-006: pass. One command (`task verify`, the same as `verify:ci`) runs all PR checks, without a cluster or a credential.
- SC-008: not measured locally. Cluster times: "Measured times (T084)".
- Quickstart text changed: scenario 1 (status `bounded`; the 10 min limit is per part),
  scenario 2 (summary lines, the counterexample command), scenario 3 (run the seeded patch), scenario 6 (`--context` on the prod refusal).

## Measured times (T084)

Date: 2026-12-12. SC-004: each PR part and each weekly part at most its budget. SC-008: dev `verify:runtime` ≤ 15 min, prod `verify:probe` ≤ 1 min.

| Measure | Run | Result |
| --- | --- | --- |
| Cold CI PR time (all jobs, wall time) | CI run 48969794144 (PR #3) | 9 min; slowest verify part code-defects-control-api 4.3 min |
| dev `verify:runtime` | after promotion 5caf127 | pass; history export 151 s, history trace 15 s, the other checks 0.1 s each |
| prod `verify:probe` | — | `not_run`: prod is undeployed since 2026-12-10 (`deploy/environments/prod/README.md`) |

Weekly parts, verify-weekly runs 48971489454 and 48996915431 (CI, minutes; budget = `full.part_budget`):

| Part | Run 48971489454 | Run 48996915431 | Budget |
| --- | --- | --- | --- |
| models | 47.0 pass | 54.0 pass | 60 |
| kani | 45.7 pass | 51.1 fail: `kani-mutants` above its 30 min check budget | 90 |
| exhaustive | 9.9 pass | 7.5 pass | 60 |
| conformance-control-api | 6.5 fail: Quint heap | 13.2 pass | 50 |
| conformance-credential-broker | 5.8 fail: Quint heap | 10.9 pass | 40 |
| conformance-agent-runtime | 25.1 pass | 27.8 pass | 40 |
| code-defects | 23.7 pass | 10.1 pass | 45 |
| code-mutants-control-api | 49.6 fail: 5 missed | 33.1 pass | 105 |
| code-mutants-agent-runtime | 25.3 fail: 4 missed | 24.1 pass | 45 |
| code-mutants-credential-broker | 9.6 pass | 11.5 pass | 45 |

- Run 48971489454 failures: fixed in PR #4 (Quint trace batches; driver checks for 9 surviving mutants).
- Run 48996915431: `kani-mutants` ran 1,670 s in the first run and over 1,800 s in the second. Its full check budget is now 50 min (`bounds.yaml`).
- models used 54 of 60 min. If it grows: split it into more parts.

## Dev results (T055, T083)

Date: 2026-12-12. dev runs CI run 48886736266 (commit 1679825), promoted in 8c73e0c.

| Check | Result | Time |
| --- | --- | --- |
| `task verify:probe -- --context k3s-apps --environment dev` | pass (4 checks) | 0.1-0.2 s each (SC-008: ≤ 1 min) |
| `task verify:runtime -- --context k3s-apps --environment dev` | pass (e2e 40/40, history export, history trace, token revoked) | 133 s (SC-008: ≤ 15 min) |
| `task evals:measure` + `task evals:check` (with `--node-exec`, quiet stack) | pass | idle CPU 0.1-0.4 m per service; TTFO p90 5.9 s |


After the convergence merge (2026-12-12): dev runs CI run 48971460622 (commit f89cd78), promoted in 5caf127 (telemetry 0.2.3, 1 s probe, audit sweeper).

| Check | Result | Time |
| --- | --- | --- |
| `task verify:probe -- --context k3s-apps --environment dev` | pass (4 checks) | 0.1-0.2 s each |
| `task verify:runtime -- --context k3s-apps --environment dev` | pass (probes, health, history export, history trace, token revoked) | history export 151 s, trace 15 s |
| `task evals:measure` + `task evals:check` (with `--node-exec`, quiet stack) | pass | idle CPU 0.3-0.8 m per service; credential-broker 0.3 m with the sweeper; TTFO p90 7.5 s |

- **Probe timers on vs off:** the off values are `dev-latest.json` before this promotion (images without probes).
  Idle CPU stays at 0.1-1 m in both. Idle memory stays within budget (control-api 19.7 MiB of 24).
  The probe runs 3 small queries per 5 min. No budget change is needed.
- **Measure on a quiet stack.** Two earlier measures failed: each started its idle samples right after another measure's runs,
  and the node was busy (TTFO 10-11 s). Wait 2 minutes after a rollout, an e2e test or a measure.
  `evals.py measure_idle` does not wait for the metrics to settle (follow-up).
- **`verify:runtime` needs `cargo` on `PATH`** for the e2e credential probe test (`export PATH=$HOME/.cargo/bin:$PATH`).

## Test results (T115)

Date: 2026-12-12. test is undeployed since 2026-12-10 (`deploy/environments/test/README.md`).

| Check | Result | Reason |
| --- | --- | --- |
| `task verify:runtime -- --context k3s-ci --environment test --run-ids-file <file>` | `not_run` | test is undeployed: no stack on k3s-ci, so the `evals-test` gate starts no runs (FR-022a, edge case "Environment not available"). The check was not started. |

- After a test redeploy on k3s-ci: run the `evals-test` gate. It runs `verify:runtime` on the runs of the gate. Record the result here.

## Escapes

An escape is a defect in a property that a check claims to cover.
It counts if it reaches `main` or an environment (SC-007).

- File one GitHub issue per escape with the label `verification-escape`.
- Record the property id, e.g. `P-RUN-01`, and the check id, e.g. `quint-safety-run-store`.
- Record how it escaped, e.g. the model omits a step, the bounds are too small, or the check is wrong.
- Record the fix: a new property or seeded defect, a model change, larger bounds, or a check fix.
- Link the commit of the new property or seeded defect. Close the issue within one release.

## Coverage: current state

User Story 1 set 14 properties to `proved`. User Story 3 set P-FN-01 to P-FN-04 to `bounded`. User Story 2 set P-TOKEN-02 to `conformance_checked` (its rule is SQL). T095 set P-AUDIT-03 to `conformance_checked`. Now: 21 properties: 13 proved, 4 bounded, 2 conformance_checked, 2 not_covered (2026-12-12, `task verify:coverage`).
P-AUDIT-03 is `conformance_checked` (T095, owner decision 2026-12-12: "add a sweeper"; it closes the T074 deviation).
The broker sweeper (`internal/sweep.rs`) ends each `pending` record older than the sweep age (`unknown_result`).
`quint-safety-run-audit` proves it in ticks under a timing assumption: a sweep each interval, and each sweep succeeds.
Its seeded defects: two model mutants (`mutants/P-AUDIT-03/`) and the code defect `sweep-age-in-minutes.patch`.
`mbt-run-tokens` drives the real sweep (rule in SQL, as P-TOKEN-02). The probe detects a broken timing assumption.
P-CRED-01 and P-CRED-02 are `not_covered`: User Story 4 (information flow) is deferred (FR-008).
P-TOKEN-02 is `conformance_checked`: the rule is SQL; the conformance check `mbt-run-tokens` links the model to it.
T095 measurements (2026-12-12, warm caches): `quint-safety-run-audit` pr 10 s (179,528 states), full 113 s
(5,197,618 states, 3.0 GiB); `task verify:model` 179 s; `task verify:model-mutants` 155 s (21 mutants);
`task conformance` (credential-broker, 1,000 traces) 165 s, 0.8 GiB; defect `sweep-age-in-minutes` killed in 37 s.
Each property with level dev, test, or prod has a runtime check (probe or history validation).
`task verify:coverage` passes. `task verify:ci` (part `ci-tools`) fails on a coverage gap (FR-011).
