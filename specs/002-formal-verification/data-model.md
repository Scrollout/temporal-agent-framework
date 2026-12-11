# Data Model: Formal Verification of Framework Correctness

**Feature**: [spec.md](spec.md) | **Research**: [research.md](research.md) | **Date**: 2026-12-11

This feature stores no data in a service database, with one exception: the invariant probe functions are read-only.
The entities below are files in the repository and check results in CI.

## Property (file: `tools/verification/properties.yaml`, the coverage list, FR-010)

| Field | Type | Rules |
| --- | --- | --- |
| id | string | Unique. Format `P-<area>-<nn>`, e.g. `P-RUN-01`. Areas: `RUN` (run lifecycle), `CHUNK`, `LIMIT`, `TOKEN`, `AUDIT`, `WF` (workflow cleanup), `REC` (reconciler), `FN` (function level), `CRED` (deferred, US4). |
| statement | string | One sentence, e.g. "A final run state never changes". |
| kind | enum | `safety`, `liveness`, `function`. |
| source | string | Link to the source requirement, e.g. `specs/001-tracer-bullet/data-model.md#state-transitions`. |
| checks | list of Check.id | At least one, unless status is `not_covered`. |
| mutants | list of path | At least one if status is `proved` or `conformance_checked` (FR-015). |
| levels | list of enum | Subset of `local`, `pr`, `weekly`, `dev`, `test`, `prod` (FR-021). |
| status | enum | `proved`, `conformance_checked`, `not_covered`. |
| notes | string, optional | Reasons for bounds and trusted assumptions. |

Validation: `task verify:coverage` fails if a property has no check, no mutant, or no level. It also fails if a check names an unknown property.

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
| P-AUDIT-03 | No audit record stays `pending` longer than the configured age. | liveness | dev, test, prod |
| P-WF-01 | Each run that ends, on any path and after any worker restart, eventually has its sandbox deleted and its token revoked. | liveness | pr, weekly, dev, test |
| P-WF-02 | No chunk reaches control-api after `reportState` for the run. | safety | pr, weekly, dev, test |
| P-WF-03 | A replayed workflow step changes nothing (idempotent activities). | safety | pr, weekly |
| P-REC-01 | Each stored run eventually has a workflow or a final state, and never two workflows. | liveness | pr, weekly, dev, test, prod |
| P-FN-01 | `redact` output contains no `sk-ant-` key and no `rtk_` token, for all inputs up to the bound. | function | pr, weekly |
| P-FN-02 | `sanitize_reason` output contains no secret marker and is at most 500 characters. | function | pr, weekly |
| P-FN-03 | Token format and `runId` validation accept only well-formed values. | function | pr, weekly |
| P-FN-04 | The checked functions never panic, overflow, or read out of bounds, up to the bound. | function | pr, weekly |

The `dev`, `test`, and `prod` levels of a property use its runtime form (invariant probe or history trace validation), not the proof.

## Model (files: `*.qnt`)

| Model | File | Owner | Components and events |
| --- | --- | --- | --- |
| Run store | `services/control-api/verification/run_store.qnt` | control-api | start (with limit), append chunks, set final state, stop, reconcile scan |
| Run tokens and audit | `services/credential-broker/verification/run_tokens.qnt` | credential-broker | issue (re-issue revokes), consume, revoke, expire, begin and complete use |
| Run workflow | `services/agent-runtime/verification/run_workflow.qnt` | agent-runtime | activities ok, fail, or time out; stop signal at any step; worker restart; retries |
| Run lifecycle protocol | `tools/verification/protocol/run_lifecycle.qnt` | maintainers | imports the three models and connects them through the published contracts |

Each model file starts with a header block: scope, assumptions with links (FR-009), fairness assumptions, and the constants of each bound profile.

## Bound profile (file: `tools/verification/bounds.yaml`)

| Profile | Runs | Run limit | Worker restarts | Retries per step | Kani input bytes | Conformance traces | Time budget |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `pr` | 3 | 2 | 2 | 2 | per harness (research R4) | 1,000 per component | 10 min in total |
| `full` | 6 | 4 | 4 | 4 | per harness (research R4) | 10,000 per component | 2 h in total |

Each check has its own time budget inside the total. A check that exceeds its budget fails (FR-013).

## Check

| Field | Type | Rules |
| --- | --- | --- |
| id | string | e.g. `quint-safety-run-lifecycle`, `kani-redact`, `mbt-run-store`, `history-trace`, `probe-control-api`. |
| kind | enum | `model_safety`, `model_liveness`, `mutation`, `conformance`, `history_trace`, `function_proof`, `invariant_probe`. |
| task | string | The Task command that runs it (contract: [check-cli.md](contracts/check-cli.md)). |
| profile | enum | `pr`, `full`, or `runtime`. |
| result | object | Written to `tools/verification/results/<check-id>.json`: `status` (`pass`, `fail`, `timeout`), bounds, seed, duration, tool versions, counterexample path. |

## Counterexample

- Model checks: the ITF trace (JSON) from Quint, plus a readable table: step number, action, and the changed variables of each component (FR-004).
- Conformance checks: the trace, the step that differs, the model state, and the observed state.
- Kani: the concrete failing input (bytes and UTF-8 text).
- Stored as a CI artifact `verification-<check-id>` for 30 days.

## Invariant probe (runtime form; FR-022)

Each service has one `SECURITY DEFINER` function `invariant_violations()`, owned by `<db>_migrator`, and with `EXECUTE` granted to `<db>_runtime`. It returns `(property_id text, violations bigint)`. It returns counts only.

| Service | property_id | Count of |
| --- | --- | --- |
| control-api | `P-LIMIT-01` | owners with more `running` runs than the configured maximum (the maximum is a function argument) |
| control-api | `P-CHUNK-01` | chunks with `created_at` after the `ended_at` of their run |
| control-api | `P-CHUNK-02` | runs whose `last_seq` differs from the highest stored `seq` |
| control-api | `P-REC-01` | `running` runs older than the configured maximum run age |
| credential-broker | `P-TOKEN-02` | tokens with `request_count > request_limit` (defence in depth; a constraint also blocks it) and runs with more `forwarded` records than the sum of their token limits |
| credential-broker | `P-AUDIT-03` | `pending` records older than the configured age |

- Configuration (VIII): `INVARIANT_PROBE_INTERVAL_SECONDS` (default 300), `INVARIANT_MAX_RUN_AGE_SECONDS` (control-api), `INVARIANT_MAX_PENDING_AGE_SECONDS` (broker).
- Metric: gauge `control_api.invariant.violations` / `credential_broker.invariant.violations`, attribute `property` only.
- Queries live in `queries/invariants/violations.sql` (no SQL text in Rust).
- Tests: the runtime role sees counts only. A seeded bad row gives a count of 1. The function reads across owners but returns no owner.

## State transitions

This feature adds no state machine to the product.
A check result moves `pending → pass | fail | timeout` once per CI run.
