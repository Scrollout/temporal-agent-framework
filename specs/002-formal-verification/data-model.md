# Data Model: Formal Verification of Framework Correctness

**Feature**: [spec.md](spec.md) | **Research**: [research.md](research.md) | **Date**: 2026-12-11

This feature stores no data in a service database. Exceptions: the invariant probe functions (read-only), and the audit sweeper of credential-broker (T095), which ends old `pending` audit records.
The entities below are files in the repository and check results in CI.

## Property (file: `tools/verification/properties.yaml`, the coverage list, FR-010)

| Field | Type | Rules |
| --- | --- | --- |
| id | string | Unique. Format `P-<area>-<nn>`, e.g. `P-RUN-01`. Areas: `RUN` (run lifecycle), `CHUNK`, `LIMIT`, `TOKEN`, `AUDIT`, `WF` (workflow cleanup), `REC` (reconciler), `FN` (function level), `CRED` (deferred, US4). |
| statement | string | One sentence, e.g. "A final run state never changes". |
| kind | enum | `safety`, `liveness`, `function`. |
| source | string | Link to the source requirement, e.g. `specs/001-tracer-bullet/data-model.md#state-transitions`. |
| checks | list of Check.id | At least one, unless status is `not_covered`. |
| code | list of path | The code files that the property describes. CI uses it as the trigger of the PR level (FR-011); weekly code mutation uses it (SC-003). |
| mutants | list of path | At least one for each property (FR-015). For a runtime-only property: the probe test with its seeded bad record. |
| bounds | object | The bound of each check and its reason, e.g. the Kani input length (FR-007, FR-010). |
| levels | list of enum | Subset of `local`, `pr`, `weekly`, `dev`, `test`, `prod` (FR-021). |
| status | enum | `proved`, `bounded`, `conformance_checked`, `not_covered`. `bounded`: a bounded exhaustive test checks the property where the proof tool does not fit its budget (FR-007); not a proof for all inputs up to the bound. |
| notes | string, optional | Reasons for bounds and trusted assumptions. |

Validation: `task verify:coverage` fails in these cases:

- a property has no check, no mutant, no level, or no `code` (except `CRED` properties with status `not_covered`);
- a check names an unknown property;
- a property names a level that the levels table (`tools/verification/README.md`, FR-021) does not give to its check.

### Properties of the first release (User Story 1 and User Story 3)

| ID | Statement | Kind | Levels |
| --- | --- | --- | --- |
| P-RUN-01 | A final state (`completed`, `stopped`, `failed`) never changes. | safety | pr, weekly |
| P-RUN-02 | `ended_at` is set once, on the first move to a final state. | safety | pr, weekly |
| P-RUN-03 | A stop on a final run changes nothing. | safety | pr, weekly |
| P-LIMIT-01 | The number of `running` runs of one owner never exceeds the configured maximum. | safety | pr, weekly, dev, test, prod |
| P-CHUNK-01 | No chunk is stored after its run is final. | safety | pr, weekly, dev, test, prod |
| P-CHUNK-02 | Chunk sequence numbers strictly increase per run; a replayed chunk changes nothing. | safety | pr, weekly, dev, test, prod |
| P-TOKEN-01 | One run has at most one active token. | safety | pr, weekly |
| P-TOKEN-02 | A token never allows more requests than its limit; a revoked or expired token allows none. | safety | pr, weekly, dev, test, prod |
| P-AUDIT-01 | Each forwarded request has an audit record written before the forward. | safety | pr, weekly |
| P-AUDIT-02 | A final audit outcome never changes. | safety | pr, weekly |
| P-AUDIT-03 | No audit record stays `pending` longer than the configured age. | liveness | pr, weekly, dev, test, prod |
| P-WF-01 | Each run that ends, on any path and after any worker restart, eventually has its sandbox deleted and its token revoked. | liveness | pr, weekly, dev, test |
| P-WF-02 | No chunk reaches control-api after `reportState` for the run. | safety | pr, weekly, dev, test |
| P-WF-03 | A replayed workflow step changes nothing (idempotent activities). | safety | pr, weekly |
| P-REC-01 | Each stored run eventually has a workflow or a final state, and never two workflows. | liveness | pr, weekly, dev, test, prod |
| P-FN-01 | `redact` output contains no `sk-ant-` and no `rtk_` that is followed by a word character (`[A-Za-z0-9_\-+/=.]`), for all inputs up to the bound. | function | pr, weekly |
| P-FN-02 | `sanitize_reason` output contains no secret marker and is at most 500 characters. | function | pr, weekly |
| P-FN-03 | Token format and `runId` validation accept only well-formed values. | function | pr, weekly |
| P-FN-04 | The checked functions never panic, overflow, or read out of bounds, up to the bound. | function | pr, weekly |

The `dev`, `test`, and `prod` levels of a property use its runtime form (invariant probe or history trace validation), not the proof.
P-AUDIT-03 and P-WF-02 are listed in User Story 1 since the checklist review. P-AUDIT-03 was runtime-only until T095 (runtime-monitor decision of T074, replaced 2026-12-12). Now the broker audit sweeper ends each `pending` record older than `INVARIANT_MAX_PENDING_AGE_SECONDS` − `BROKER_AUDIT_SWEEP_INTERVAL_SECONDS` − 5 s (outcome `unknown_result`; plan.md Complexity Tracking). `quint-safety-run-audit` checks it under a timing assumption, with seeded defects in `mutants/P-AUDIT-03/`; `mbt-run-tokens` drives the real sweep; its status is `conformance_checked`. The probe still counts old `pending` records: it detects a broken timing assumption (FR-015 seeded defect: the probe test).
The run limit of P-LIMIT-01 is per owner. With one fixed owner, it equals the limit per environment (spec 001, FR-007b).

## Model (files: `*.qnt`)

| Model | File | Owner | Components and events |
| --- | --- | --- | --- |
| Run store | `services/control-api/verification/run_store.qnt` | control-api | start (with limit), append chunks, set final state, stop, reconcile scan |
| Run tokens and audit | `services/credential-broker/verification/run_tokens.qnt` | credential-broker | issue (re-issue revokes), consume, revoke, expire, begin and complete use |
| Run workflow | `services/agent-runtime/verification/run_workflow.qnt` | agent-runtime | activities ok, fail, or time out; stop signal at any step; worker restart; retries |
| Run lifecycle protocol | `tools/verification/protocol/run_lifecycle.qnt` | maintainers | imports the three models and connects them through the published contracts |

Each model file starts with a header block:

- scope and owner;
- platform assumptions with links (FR-009): Temporal activities run at least once; signals to one workflow are delivered in order; a workflow ID has at most one open execution (the reconciler start is idempotent); PostgreSQL `READ COMMITTED` with the advisory lock of `lock_starts.sql`; the row lock of the conditional `UPDATE` in `consume_run_token`; `NOTIFY` is delivered at commit;
- fairness assumptions of each liveness property, e.g. "a worker eventually runs a workflow task", "control-api is eventually reachable" (needed by the unbounded `reportState` retries);
- each scaled constant (e.g. `MAX_WORKER_LOSSES` 20 → 2) with the reason that the scaled model still covers the same defect classes;
- the constants of each bound profile.

**Legacy variants**: the workflow model has one variant per versioning patch (`delete-sandbox-pod`, `worker-loss-budget`, `execute-time-bound`). The history checker picks the variant from the patch markers in a history. A history without `delete-sandbox-pod` is checked without the pod-delete clause of P-WF-01.

## BoundProfile (file: `tools/verification/bounds.yaml`)

| Field | Type | Rules |
| --- | --- | --- |
| name | enum | `pr`, `full`. |
| runs | integer | `pr` = 3; `full` = 6 (FR-012a: at least double `pr`). |
| run_limit | integer | `pr` = 2; `full` = 4. |
| worker_restarts | integer | `pr` = 2; `full` = 4. |
| retries_per_step | integer | `pr` = 2; `full` = 4. |
| kani_input_bytes | map of harness → integer | Per harness, from research.md R4 (e.g. `redact`: `pr` = 12, `full` = 20). |
| exhaustive_length | map of function → integer | Per bounded exhaustive test: the input length in symbols of its alphabet (research.md R4; e.g. `redact`: `pr` = 5, `full` = 6). `full` ≥ `pr`. |
| conformance_traces | integer | Per component: `pr` ≥ 1,000 (SC-003); `full` ≥ 10,000. |
| time_budget | map of check id → duration, plus `total` | `total`: `pr` ≤ 10 min; `full` ≤ 2 h, per weekly part (SC-004). |
| part_budget | map of weekly part → duration (`full` only) | Each ≤ `time_budget.total`. One weekly CI job per part (SC-004). |

Each check has its own time budget inside the total. A check that exceeds its budget fails (FR-013).

## Check

| Field | Type | Rules |
| --- | --- | --- |
| id | string | e.g. `quint-safety-run-lifecycle`, `kani-redact`, `mbt-run-store`, `history-trace`, `probe-control-api`. |
| kind | enum | `model_safety`, `model_liveness`, `mutation`, `conformance`, `history_trace`, `function_proof`, `bounded_test`, `invariant_probe`, `dependency_health`. `bounded_test`: a bounded exhaustive test (FR-007, research.md R4). |
| task | string | The Task command that runs it (contract: [check-cli.md](contracts/check-cli.md)). |
| profile | enum | `pr`, `full`, or `runtime`. |
| result | object | Written to `tools/verification/results/<check-id>.json`: `status` (`pass`, `fail`, `timeout`, `not_run`; `not_run` carries a `reason`, e.g. environment undeployed or runner offline), bounds, seed, duration, tool versions, counterexample path. |

## Counterexample

- Model checks: the ITF trace (JSON) from Quint, plus a readable table: step number, action, and the changed variables of each component (FR-004).
- Conformance checks: the trace, the step that differs, the model state, and the observed state.
- Kani: the concrete failing input, printed as escaped hex bytes, never as raw text (FR-016a).
- Stored as a CI artifact `verification-<check-id>` for 30 days. Never committed.
- Runtime levels (dev, test): only the result leaves the runner: property, pass or fail, step number. The exported history stays on the runner (FR-022a).

## InvariantProbe (runtime form; FR-022)

Each service has one `SECURITY DEFINER` function `invariant_violations()`, owned by `<db>_migrator`, and with `EXECUTE` granted to `<db>_runtime`. It returns rows of the fields below, counts only.

| Field | Type | Rules |
| --- | --- | --- |
| property_id | text | One of the probe properties in the table below; fixed order. |
| violations | bigint | ≥ 0. A count only; never a record value. |
| interval_seconds | configuration `INVARIANT_PROBE_INTERVAL_SECONDS` | Default 300, minimum 60. Same default in each environment. |
| max_run_age_seconds | configuration `INVARIANT_MAX_RUN_AGE_SECONDS` (control-api) | Default 5400: the 60 min bound of `executeInSandbox` plus 30 min margin. |
| max_pending_age_seconds | configuration `INVARIANT_MAX_PENDING_AGE_SECONDS` (credential-broker) | Default 900. |
| statement_timeout | fixed | 1 s per probe run. |
| checked_at | timestamp | Time of the last finished probe run; a property of the service's probe result, not of a row. |

| Service | property_id | Count of |
| --- | --- | --- |
| control-api | `P-LIMIT-01` | owners with more `running` runs than the configured maximum (the maximum is a function argument) |
| control-api | `P-CHUNK-01` | chunks with `created_at` after the `ended_at` of their run |
| control-api | `P-CHUNK-02` | runs whose `last_seq` differs from the highest stored `seq` |
| control-api | `P-REC-01` | `running` runs older than the configured maximum run age |
| credential-broker | `P-TOKEN-02` | tokens with `request_count > request_limit` (defence in depth; a constraint also blocks it) and runs with more `forwarded` records than the sum of their token limits |
| credential-broker | `P-AUDIT-03` | `pending` records older than the configured age |

- Configuration (VIII): the fields `interval_seconds`, `max_run_age_seconds`, `max_pending_age_seconds` above.
- Hardening: `SET search_path = pg_catalog, public`, owner `<db>_migrator`, `EXECUTE` revoked from `PUBLIC` and granted only to `<db>_runtime`, statement timeout 1 s.
- Exception to ADR-0017: the function reads across owners (it bypasses RLS as its owner). It returns no owner and no record value. ADR-0021 records the exception.
- The function has its own migration. During a rollout, old and new service versions call the same function; a changed function gets a new name.
- Metric: gauge `control_api.invariant.violations` / `credential_broker.invariant.violations`, attribute `property` only.
- Queries live in `queries/invariants/violations.sql` (no SQL text in Rust).
- Tests: the runtime role sees counts only. A seeded bad row gives a count of 1. The function reads across owners but returns no owner.

## DependencyHealth (FR-022)

| Field | Type | Rules |
| --- | --- | --- |
| name | enum | `database`, `temporal`, `worker`. |
| status | enum | `ok`, `unreachable`, `timeout`, `stale`. No other value. |
| checked_at | timestamp | Time of the last check on the probe timer. |

| Service | `name` | Check |
| --- | --- | --- |
| control-api | `database` | `SELECT 1` with a 1 s timeout |
| control-api | `temporal` | a describe call on the Temporal namespace with a 1 s timeout |
| control-api | `worker` | a describe call on the run task queue (from `CONTROL_API_TASK_QUEUE_PREFIX`): at least one poller seen; otherwise `unreachable` |
| credential-broker | `database` | `SELECT 1` with a 1 s timeout |

- agent-runtime gets no endpoint: it has no HTTP listener, and a new one would need a port, a Service, and a NetworkPolicy. control-api reports the worker state through Temporal (the `worker` row).
- It runs on the probe timer and returns the last result. It reports only `name` and `status`.
- Readiness and liveness stay on the TCP socket probes.

## State transitions

This feature adds no state machine to the product.
A check result moves `pending → pass | fail | timeout | not_run` once per run.
