---
type: Architecture Section
title: "10. Quality Requirements"
description: "arc42 section 10: all relevant quality requirements, refining the top quality goals with concrete scenarios."
tags: [arc42, architecture, arc42-section-10]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-12T03:00:00Z" }
sources:
  - id: constitution-v3-0-1
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md
    title: "constitution v3.0.1 principles I, IV, V, VI, VII, IX: credential test, sandbox, control, budgets, test-first, slices"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: owner-decisions
    resource: "Project owner, Claude Code session of 2026-12-08, after the first documentation commit: budgets come from evals scored against a rubric, not estimates; all agent work runs in microVMs (not stored in the repository)"
    title: "Owner decisions 2026-12-08: evals-based budgets; agent work in microVMs"
  - id: spec
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/spec.md?plain=1#L135-L198"
    title: "spec.md FR-001 to FR-017, SC-001 to SC-008: durability, stop, audit, empty prompt, one build"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: service-yaml
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services
    title: "services/*/service.yaml budgets: dev baseline of 2026-12-10, commit 270c207"
    last_modified: "2026-12-10T10:17:14+02:00"
  - id: evals
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/03e72554c4b936fbdcff1efc58c2818416b1267d/tools/evals
    title: "tools/evals README.md and RUBRIC.md: headroom rubric, baselines per environment, gate, dev result"
    last_modified: "2026-12-10T15:17:18+02:00"
  - id: test-results
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/03e72554c4b936fbdcff1efc58c2818416b1267d/tools/evals/results
    title: "results/test-latest.json and test-baseline.json: test (k3s-ci) measurements of 2026-12-10"
    last_modified: "2026-12-10T15:17:18+02:00"
  - id: evals-test-workflow
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/03e72554c4b936fbdcff1efc58c2818416b1267d/.github/workflows/evals-test.yml#L1-L5"
    title: "evals-test.yml header: wait for promoted digests, measure, fail; runner labels self-hosted, k3s-ci"
    last_modified: "2026-12-10T15:17:18+02:00"
  - id: gate-run
    resource: https://github.com/Scrollout/temporal-agent-framework/actions/runs/48559782158
    title: "evals-test run 48559782158 (2026-12-10, runner k3s-ci-evals): first gate run passed"
  - id: agent-runtime-service
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/642b817a150c48c3475000884631ff1e8fd4d009/services/agent-runtime/service.yaml#L1-L13"
    title: "agent-runtime service.yaml: purpose includes the agent runner image; budgets incl. run_memory_mib 880"
  - id: test-readme
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/a8fd06f977f7a1928eb1a6969b04dafbc7e7a1cd/deploy/environments/test/README.md?plain=1#L108"
    title: "test README.md: T189 record, dev and test on images of CI run 48578016966"
    last_modified: "2026-12-10T18:13:27+02:00"
  - id: test-readme-t084
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/33f1dcc79590f7c49393486b2153da033ce7bd01/deploy/environments/test/README.md?plain=1#L113-L118"
    title: "test README.md: T084 e2e record (37 passed, retries 33.4/5.9/5.4 s, Playwright 7/7)"
    last_modified: "2026-12-10T16:40:22+02:00"
  - id: dev-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/a8fd06f977f7a1928eb1a6969b04dafbc7e7a1cd/deploy/environments/dev/README.md
    title: "dev README.md: us1 37 passed, us4 retry timings, reconnect.spec.ts, T189 CI-image record"
    last_modified: "2026-12-10T18:13:27+02:00"
  - id: plan
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/plan.md?plain=1#L64"
    title: "plan.md Constitution Check IX: own Cargo projects, libs/telemetry by version tag"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: properties
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/2d116a2a54ea67194a8f7d22c1bc4d07e0688a32/tools/verification/properties.yaml"
    title: "properties.yaml at 2d116a2: 21 properties of spec 002 with source, checks, levels, status; 13 proved, 4 bounded, 1 conformance_checked (P-TOKEN-02), 3 not_covered"
    last_modified: "2026-12-12T01:03:26+02:00"
  - id: plan-deviations
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/ddcabccf414d0dd66c42b5807eccf8c946bd1849/specs/002-formal-verification/plan.md?plain=1#L175-L176"
    title: "spec 002 plan.md Complexity Tracking at ddcabcc: FR-012a amended (proof at 1 run, random search and run-limit proof at 3 and 6 runs), P-AUDIT-03 runtime monitor; owner decisions 2026-12-12"
    last_modified: "2026-12-12T01:10:40+02:00"
  - id: us1-commit
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/1a427839260467caabc77a3806677d6410dcc7c8"
    title: "commit 1a42783: Quint models checked with TLC at pr bounds (143 s), 19 model mutants killed"
    last_modified: "2026-12-11T18:51:12+02:00"
  - id: t095-sweeper
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/002-after-merge/services/credential-broker"
    title: "Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, plan.md Complexity Tracking; owner decision 2026-12-12 \"add a sweeper\""
  - id: spec-002
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/581b302f8230f025fce7194e6446b4505f2407fe/specs/002-formal-verification/spec.md"
    title: "spec 002 SC-001 to SC-004: properties proved or conformance-checked, seeded defects, PR checks under 10 min"
    last_modified: "2026-12-11T16:20:36+02:00"
---

This section refines the quality goals into measurable requirements and scenarios.
The five top goals are in [Introduction and Goals](01-introduction-and-goals.md#quality-goals); this
section only references them. It adds the requirements of lower priority and the budgets.

## Quality Requirements Overview

| Category (ISO 25010) | Requirement | Scenarios |
| --- | --- | --- |
| Security: confidentiality | Top goal 1. Agents cannot read the credential; a test proves it for each feature that touches credentials.[^constitution-v3-0-1] | QS-1 |
| Reliability: recoverability | Top goal 2. A run survives a restart of the component that executes it; side effects do not repeat.[^spec] | QS-2, QS-3 |
| Security: integrity | Top goal 3. Default-deny sandbox per run; all agent work runs in microVMs ([ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md)).[^constitution-v3-0-1] | QS-1 |
| Interaction capability: controllability | Top goal 4. Stop takes effect within the control-latency budget; reconnect shows the state and the output so far.[^spec] | QS-4, QS-8 |
| Performance efficiency | Top goal 5. Budgets per component; idle services hold no per-run compute.[^constitution-v3-0-1] | QS-5, QS-6, QS-7 |
| Security: accountability | Each use of the credential has an audit record with the run and the time.[^spec] | — |
| Interaction capability: user error protection | An empty prompt is rejected before a run starts. A failure has a readable reason.[^spec] | — |
| Compatibility: interoperability | The CLI offers machine-readable output (JSON lines).[^spec] | — |
| Functional suitability: functional correctness | The run lifecycle, run-token, and audit rules hold for all cases within stated bounds; each property has a formal check and a seeded defect ([ADR-0021](decisions/adr-0021-formal-verification.md)).[^spec-002] | QS-12 |
| Maintainability: testability | Test-first; no live model calls by default.[^constitution-v3-0-1] Property tests, contract fuzzing, line coverage minimums, and static analysis run in CI; fuzzing runs weekly ([Crosscutting Concepts](08-crosscutting-concepts.md)). | — |
| Flexibility: portability | One build runs in dev, test, and prod; only configuration differs.[^spec] | QS-9 |
| Maintainability: modularity | Each slice builds, tests, and deploys on its own and can move to its own repository.[^constitution-v3-0-1] | QS-10 |

## Budgets

Budgets come from evals scored against a rubric; they are not estimated.[^owner-decisions] Budget =
measured value × headroom (memory 1.25, CPU 2.0, latency 1.5), rounded up to a step, never below
a floor.[^evals]

Each environment has its own baseline (`results/<env>-baseline.json`), and its budgets come from
that baseline only. Node size and the measuring method differ per environment.[^evals] dev is the
reference environment: `service.yaml` holds the dev budgets.[^evals][^service-yaml]

| Component | Budget | dev | test |
| --- | --- | --- | --- |
| control-api | Idle memory; idle CPU | 24 MiB; 10 m | 24 MiB; 10 m |
| control-api | Time to first output (p90) | 10200 ms | 9400 ms |
| control-api | Stop latency (p90) | 500 ms | 500 ms |
| agent-runtime | Idle memory; idle CPU | 16 MiB; 10 m | 16 MiB; 10 m |
| agent-runtime | Memory per running run | 880 MiB (microVM included) | 384 MiB (node delta only) |
| credential-broker | Idle memory; idle CPU | 16 MiB; 10 m | 16 MiB; 10 m |

Baselines: dev, 2026-12-10, commit `270c207`[^service-yaml]; test (k3s-ci), 2026-12-10, images of
CI run `48531431979`, overlays at commit `64bef52`.[^test-results] The test baseline uses no
node shell (`--node-exec`), so its memory per run is the node delta only.[^evals] The sandbox runner
has no budget of its own; its memory is inside the per-run budget of agent-runtime.[^agent-runtime-service]

**Gate.** On every push and pull request, CI checks each committed result against the budgets of its
environment, on a hosted runner without a cluster.[^evals] After each promotion to test,
`.github/workflows/evals-test.yml` waits until k3s-ci runs the promoted digests, measures, and fails
on a regression.[^evals-test-workflow] That job needs a self-hosted runner with the labels
`self-hosted` and `k3s-ci`.[^evals-test-workflow] The runner `k3s-ci-evals` is registered; the first gate run
passed on 2026-12-10 with all test results within the budgets.[^gate-run]

## Quality Scenarios

Status "verified in dev" or "verified in test" means a recorded test result on the stack of that environment.

| ID | Stimulus and environment | Response | Measure | Status |
| --- | --- | --- | --- | --- |
| QS-1 | Code in a sandbox hunts for the credential (credential probe). | The credential is in no output, log, trace, or stored history. | 0 occurrences (SC-005).[^spec] | Verified in dev: the probe is part of `us1_start_stream.sh`, 37 passed, 0 failed.[^dev-readme] Verified in test: 37 passed, 0 failed.[^test-readme-t084] |
| QS-2 | The agent-runtime worker crashes during a run (pod force-deleted). | The retry reattaches to the same sandbox pod; the run completes. | Retry after the heartbeat timeout (30 s); one sandbox pod; one model request.[^dev-readme] | Verified in dev: retry 33.1 s after the kill.[^dev-readme] Verified in test: 33.4 s.[^test-readme-t084] |
| QS-3 | The worker gets SIGTERM during a run (delete or rollout). | The activity fails retryable; the retry starts at once on the new worker. | Retry 4 s to 20 s after the SIGTERM.[^dev-readme] | Verified in dev: 5.7 s (delete), 6.0 s (rollout).[^dev-readme] Verified in test: 5.9 s (delete), 5.4 s (rollout).[^test-readme-t084] |
| QS-4 | A user stops a streaming run; idle stack, mock model. | No output after `stopped`; the text so far stays. | p90 stop latency ≤ 500 ms; 0 parts after the stop.[^evals] | Measured in dev: p90 38 ms; no text after `stopped` in 5 of 5.[^evals] Measured in test: p90 171 ms; no text after `stopped` in 5 of 5.[^test-results] |
| QS-5 | A user starts a run; idle stack, mock model. | The first part of the answer appears before the answer is complete. | p90 time to first output ≤ 10200 ms.[^evals] | Measured in dev: p90 6746 ms; mostly the Kata pod start.[^evals] Measured in test: p90 6224 ms (test budget 9400 ms).[^test-results][^evals] |
| QS-6 | No run is running. | Services hold no per-run compute. | Idle memory and CPU within the budgets above.[^evals] | Measured in dev: 18.3 / 12.1 / 10.0 MiB; 0.5 / 0.6 / 0.2 m.[^evals] Measured in test: 14.8 / 9.3 / 4.4 MiB; 0.4 / 0.7 / 0.2 m.[^test-results] |
| QS-7 | Three runs are running. | Each run uses one microVM. | Memory per run ≤ 880 MiB.[^evals] | Measured in dev: microVM RSS 700.5 MiB.[^evals] Measured in test: node delta 303.8 MiB per run (test budget 384 MiB; no microVM RSS).[^test-results][^evals] |
| QS-8 | The UI reloads the run view during a run. | It shows the text so far; the live text continues. | No gap, no duplicate (`Last-Event-ID`).[^dev-readme] | Verified in dev: `reconnect.spec.ts` passed.[^dev-readme] Verified in test: the Playwright suite passed, 7 of 7.[^test-readme-t084] |
| QS-9 | One build is promoted from dev to test (change scenario). | It runs without change; only configuration differs. | The end-to-end scenarios pass in test without rebuild (SC-007).[^spec] | Verified in dev and test (2026-12-10): both run the images of CI run `48578016966` (commit `1b3c9d5`, task T189); `us1`–`us4`, `telemetry_check.sh`, and the Playwright suite passed in each.[^test-readme] |
| QS-10 | A slice moves to its own repository (change scenario). | It builds without code changes. | No code change; each Rust component is its own Cargo project and uses `libs/telemetry` by version tag.[^plan] | Not tested. |
| QS-11 | A user pauses an agent at depth 3 of the agent tree. | The agent pauses; the pause survives a worker restart. | Within the control-latency budget.[^constitution-v3-0-1] | Not built: the tracer bullet has no pause and no agent tree. |
| QS-12 | A change breaks a rule of the run lifecycle protocol (e.g. a stop changes a `completed` run). | The PR check fails and prints a counterexample; CI blocks the merge. | Each seeded defect fails its check; PR checks under 10 minutes (SC-002, SC-004).[^spec-002] | Verified locally at the PR bounds: 19 model mutants killed; `verify:model` 143 s ([Formal Properties](#formal-properties)).[^us1-commit] |

## Formal Properties

The coverage list `tools/verification/properties.yaml` holds each formal property, its source, checks, bounds, levels, and status.[^properties]
Status `proved` holds only within the bounds of its check; `bounded` is a bounded exhaustive test, not a proof.

| ID | Property | Kind | Status |
| --- | --- | --- | --- |
| P-RUN-01 | A final state never changes. | safety | proved |
| P-RUN-02 | `ended_at` is set once, on the first move to a final state. | safety | proved |
| P-RUN-03 | A stop on a final run changes nothing. | safety | proved |
| P-LIMIT-01 | The running runs of one owner never exceed the maximum. | safety | proved |
| P-CHUNK-01 | No chunk is stored after its run is final. | safety | proved |
| P-CHUNK-02 | Chunk sequence numbers strictly increase; a replayed chunk changes nothing. | safety | proved |
| P-TOKEN-01 | One run has at most one active token. | safety | proved |
| P-TOKEN-02 | A token never allows more requests than its limit; a revoked or expired token allows none. | safety | conformance_checked |
| P-AUDIT-01 | Each forwarded request has an audit record written before the forward. | safety | proved |
| P-AUDIT-02 | A final audit outcome never changes. | safety | proved |
| P-AUDIT-03 | No audit record stays `pending` longer than the configured age. | liveness | conformance_checked |
| P-WF-01 | Each run that ends eventually has its sandbox deleted and its token revoked. | liveness | proved |
| P-WF-02 | No chunk reaches control-api after `reportState`. | safety | proved |
| P-WF-03 | A replayed workflow step changes nothing. | safety | proved |
| P-REC-01 | Each stored run eventually has a workflow or a final state, never two workflows. | liveness | proved |
| P-FN-01 | `redact` output holds no `sk-ant-` and no `rtk_` value. | function | bounded |
| P-FN-02 | `sanitize_reason` output holds no secret marker and is at most 500 characters. | function | bounded |
| P-FN-03 | Token format and `runId` validation accept only well-formed values. | function | bounded |
| P-FN-04 | The checked functions never panic, overflow, or read out of bounds. | function | bounded |
| P-CRED-01 | The credential, or a value derived from it, reaches only the credential broker and the model provider. | safety | not covered |
| P-CRED-02 | Each flow of the dev network policies and service configuration is a flow of the information-flow model. | safety | not covered |

Source: the coverage list at commit `2d116a2`, and for P-AUDIT-03 the uncommitted working tree of T095. Counts: 21 properties; 13 `proved`, 4 `bounded`, 2 `conformance_checked`, 2 not covered.[^properties][^t095-sweeper]

* PR bounds: 3 runs, a run limit of 2, 2 worker restarts, 2 retries per step; weekly bounds double each.[^spec-002] The protocol properties are proved at 1 run; at the PR and weekly runs, a random search checks them and the run limit is proved (FR-012a, amended 2026-12-12).[^plan-deviations]
* The bounds, reductions, and trusted assumptions are risks: [Risks and Technical Debts](11-risks-and-technical-debt.md).
* P-TOKEN-02 is `conformance_checked`: its rule is SQL, so no model proves the code; the conformance check links the run-token model to the SQL.[^properties]
* P-AUDIT-03 is `conformance_checked` (T095, owner decision 2026-12-12 "add a sweeper"; it replaces the runtime-monitor decision of the same day).[^t095-sweeper][^plan-deviations] The credential-broker audit sweeper ends each `pending` record older than the configured age minus the sweep interval minus 5 s, with outcome `unknown_result`. A model check proves the property under a timing assumption (each sweep runs and succeeds); the conformance check drives the real sweep; the invariant probe detects a broken assumption.[^t095-sweeper]
* P-CRED-01 and P-CRED-02 wait for the information-flow model (spec 002 User Story 4, deferred).[^properties]

[^constitution-v3-0-1]: constitution v3.0.1 principles I, IV, V, VI, VII, IX: credential test, sandbox, control, budgets, test-first, slices
[^owner-decisions]: Owner decisions 2026-12-08: evals-based budgets; agent work in microVMs
[^spec]: spec.md FR-001 to FR-017, SC-001 to SC-008: durability, stop, audit, empty prompt, one build
[^service-yaml]: services/*/service.yaml budgets: dev baseline of 2026-12-10, commit 270c207
[^evals]: tools/evals README.md and RUBRIC.md: headroom rubric, baselines per environment, gate, dev result
[^agent-runtime-service]: agent-runtime service.yaml: purpose includes the agent runner image; budgets incl. run_memory_mib 880
[^dev-readme]: dev README.md: us1 37 passed, us4 retry timings, reconnect.spec.ts, T189 CI-image record
[^test-results]: results/test-latest.json and test-baseline.json: test (k3s-ci) measurements of 2026-12-10
[^evals-test-workflow]: evals-test.yml header: wait for promoted digests, measure, fail; runner labels self-hosted, k3s-ci
[^gate-run]: evals-test run 48559782158 (2026-12-10, runner k3s-ci-evals): first gate run passed
[^test-readme]: test README.md: T189 record, dev and test on images of CI run 48578016966
[^test-readme-t084]: test README.md: T084 e2e record (37 passed, retries 33.4/5.9/5.4 s, Playwright 7/7)
[^plan]: plan.md Constitution Check IX: own Cargo projects, libs/telemetry by version tag
[^properties]: properties.yaml at 2d116a2: 21 properties of spec 002 with source, checks, levels, status; 13 proved, 4 bounded, 1 conformance_checked (P-TOKEN-02), 3 not_covered
[^plan-deviations]: spec 002 plan.md Complexity Tracking at ddcabcc: FR-012a amended (proof at 1 run, random search and run-limit proof at 3 and 6 runs), P-AUDIT-03 runtime monitor; owner decisions 2026-12-12
[^t095-sweeper]: Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, plan.md Complexity Tracking; owner decision 2026-12-12 "add a sweeper"
[^spec-002]: spec 002 SC-001 to SC-004: properties proved or conformance-checked, seeded defects, PR checks under 10 min
[^us1-commit]: commit 1a42783: Quint models checked with TLC at pr bounds (143 s), 19 model mutants killed
