---
type: Architecture Section
title: "10. Quality Requirements"
description: "arc42 section 10: all relevant quality requirements, refining the top quality goals with concrete scenarios."
tags: [arc42, architecture, arc42-section-10]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T13:05:00Z" }
sources:
  - id: arc42-section-10
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/10_quality_requirements.adoc
    title: "arc42 template (EN), section 10: Quality Requirements"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: spec
    resource: "repository file specs/001-tracer-bullet/spec.md at commit 35623a2 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (requirements, success criteria)"
  - id: service-yaml
    resource: "repository files services/*/service.yaml at commit 35623a2 (outside the bundle)"
    title: "Service descriptors (budgets)"
  - id: evals
    resource: "repository files tools/evals/README.md and tools/evals/RUBRIC.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Evals: budget measurements, rubric, budgets per environment, gate, reference results"
  - id: test-results
    resource: "repository files tools/evals/results/test-latest.json at commit 6193d75 and tools/evals/results/test-baseline.json at the working tree of 2026-12-10 (outside the bundle)"
    title: "Eval result and baseline of test (k3s-ci, 2026-12-10)"
  - id: evals-test-workflow
    resource: "repository file .github/workflows/evals-test.yml at the working tree of 2026-12-10 (outside the bundle)"
    title: "Budget gate on test (self-hosted runner)"
  - id: owner-status
    resource: "Claude Code session of 2026-12-10 (T168): runner registration is a one-time owner step in tools/evals/README.md; not done at the time of writing (not stored in the repository)"
    title: "Session notes (T168): CI runner for k3s-ci not registered yet"
  - id: test-readme
    resource: "repository file deploy/environments/test/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Test environment: services and reference result"
  - id: dev-readme
    resource: "repository file deploy/environments/dev/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Dev environment: end-to-end records"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Constitution Check)"
---

This section refines the quality goals into measurable requirements and scenarios.[^arc42-section-10]
The five top goals are in [Introduction and Goals](01-introduction-and-goals.md#quality-goals); this
section only references them. It adds the requirements of lower priority and the budgets.

## Quality Requirements Overview

| Category (ISO 25010) | Requirement | Scenarios |
| --- | --- | --- |
| Security: confidentiality | Top goal 1. Agents cannot read the credential; a test proves it for each feature that touches credentials.[^constitution-v3-0-1] | QS-1 |
| Reliability: recoverability | Top goal 2. A run survives a restart of the component that executes it; side effects do not repeat.[^spec] | QS-2, QS-3 |
| Security: integrity | Top goal 3. Default-deny sandbox per run; all agent work runs in microVMs.[^constitution-v3-0-1][^owner-decisions] | QS-1 |
| Interaction capability: controllability | Top goal 4. Stop takes effect within the control-latency budget; reconnect shows the state and the output so far.[^spec] | QS-4, QS-8 |
| Performance efficiency | Top goal 5. Budgets per component; idle services hold no per-run compute.[^constitution-v3-0-1] | QS-5, QS-6, QS-7 |
| Security: accountability | Each use of the credential has an audit record with the run and the time.[^spec] | — |
| Interaction capability: user error protection | An empty prompt is rejected before a run starts. A failure has a readable reason.[^spec] | — |
| Compatibility: interoperability | The CLI offers machine-readable output (JSON lines).[^spec] | — |
| Maintainability: testability | Test-first; no live model calls by default.[^constitution-v3-0-1] | — |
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
CI run `48531431979`, overlays at commit `64bef52`.[^evals][^test-results] The test baseline uses no
node shell (`--node-exec`), so its memory per run is the node delta only.[^evals] The sandbox runner
has no budget of its own; its memory is inside the per-run budget of agent-runtime.[^evals]

**Gate.** On every push and pull request, CI checks each committed result against the budgets of its
environment, on a hosted runner without a cluster.[^evals] After each promotion to test,
`.github/workflows/evals-test.yml` waits until k3s-ci runs the promoted digests, measures, and fails
on a regression.[^evals-test-workflow] That job needs a self-hosted runner with the labels
`self-hosted` and `k3s-ci`.[^evals-test-workflow] The owner has not registered this runner yet, so the
gate on test is built but not active.[^owner-status]

## Quality Scenarios

Status "verified in dev" or "verified in test" means a recorded test result on the stack of that environment.

| ID | Stimulus and environment | Response | Measure | Status |
| --- | --- | --- | --- | --- |
| QS-1 | Code in a sandbox hunts for the credential (credential probe). | The credential is in no output, log, trace, or stored history. | 0 occurrences (SC-005).[^spec] | Verified in dev: the probe is part of `us1_start_stream.sh`, 37 passed, 0 failed.[^dev-readme] Verified in test: 37 passed, 0 failed.[^test-readme] |
| QS-2 | The agent-runtime worker crashes during a run (pod force-deleted). | The retry reattaches to the same sandbox pod; the run completes. | Retry after the heartbeat timeout (30 s); one sandbox pod; one model request.[^dev-readme] | Verified in dev: retry 33.1 s after the kill.[^dev-readme] Verified in test: 33.4 s.[^test-readme] |
| QS-3 | The worker gets SIGTERM during a run (delete or rollout). | The activity fails retryable; the retry starts at once on the new worker. | Retry 4 s to 20 s after the SIGTERM.[^dev-readme] | Verified in dev: 5.7 s (delete), 6.0 s (rollout).[^dev-readme] Verified in test: 5.9 s (delete), 5.4 s (rollout).[^test-readme] |
| QS-4 | A user stops a streaming run; idle stack, mock model. | No output after `stopped`; the text so far stays. | p90 stop latency ≤ 500 ms; 0 parts after the stop.[^evals] | Measured in dev: p90 38 ms; no text after `stopped` in 5 of 5.[^evals] Measured in test: p90 171 ms; no text after `stopped` in 5 of 5.[^test-results] |
| QS-5 | A user starts a run; idle stack, mock model. | The first part of the answer appears before the answer is complete. | p90 time to first output ≤ 10200 ms.[^evals] | Measured in dev: p90 6746 ms; mostly the Kata pod start.[^evals] Measured in test: p90 6224 ms (test budget 9400 ms).[^test-results][^evals] |
| QS-6 | No run is running. | Services hold no per-run compute. | Idle memory and CPU within the budgets above.[^evals] | Measured in dev: 18.3 / 12.1 / 10.0 MiB; 0.5 / 0.6 / 0.2 m.[^evals] Measured in test: 14.8 / 9.3 / 4.4 MiB; 0.4 / 0.7 / 0.2 m.[^test-results] |
| QS-7 | Three runs are running. | Each run uses one microVM. | Memory per run ≤ 880 MiB.[^evals] | Measured in dev: microVM RSS 700.5 MiB.[^evals] Measured in test: node delta 303.8 MiB per run (test budget 384 MiB; no microVM RSS).[^test-results][^evals] |
| QS-8 | The UI reloads the run view during a run. | It shows the text so far; the live text continues. | No gap, no duplicate (`Last-Event-ID`).[^dev-readme] | Verified in dev: `reconnect.spec.ts` passed.[^dev-readme] Verified in test: the Playwright suite passed, 7 of 7.[^test-readme] |
| QS-9 | One build is promoted from dev to test (change scenario). | It runs without change; only configuration differs. | The end-to-end scenarios pass in test without rebuild (SC-007).[^spec] | Verified in test (2026-12-10): ArgoCD runs the images of CI run `48531431979`; `us1`–`us4`, `telemetry_check.sh`, and the Playwright suite passed.[^test-readme] Pending in dev: the dev overlays pin the same digests, but the dev record with them is not done (see [11](11-risks-and-technical-debt.md)).[^dev-readme] |
| QS-10 | A slice moves to its own repository (change scenario). | It builds without code changes. | No code change; each Rust component is its own Cargo project and uses `libs/telemetry` by version tag.[^plan] | Not tested. |
| QS-11 | A user pauses an agent at depth 3 of the agent tree. | The agent pauses; the pause survives a worker restart. | Within the control-latency budget.[^constitution-v3-0-1] | Not built: the tracer bullet has no pause and no agent tree. |

[^arc42-section-10]: arc42 template (EN), section 10: Quality Requirements
[^constitution-v3-0-1]: Project constitution v3.0.1
[^owner-decisions]: Owner decisions (session notes)
[^spec]: Feature specification: Tracer Bullet (requirements, success criteria)
[^service-yaml]: Service descriptors (budgets)
[^evals]: Evals: budget measurements, rubric, and reference result
[^dev-readme]: Dev environment: end-to-end records
[^test-results]: Eval result and baseline of test (k3s-ci, 2026-12-10)
[^evals-test-workflow]: Budget gate on test (self-hosted runner)
[^owner-status]: Session notes (T168): CI runner for k3s-ci not registered yet
[^test-readme]: Test environment: services and reference result
[^plan]: Implementation plan: Tracer Bullet (Constitution Check)
