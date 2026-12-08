---
type: Architecture Section
title: "10. Quality Requirements"
description: "arc42 section 10: all relevant quality requirements, refining the top quality goals with concrete scenarios."
tags: [arc42, architecture, arc42-section-10]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:37:45Z" }
sources:
  - id: arc42-section-10
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/10_quality_requirements.adoc
    title: "arc42 template (EN), section 10: Quality Requirements"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
---

This section contains all relevant quality requirements. The most important ones are the quality goals of section 1.2 and are only referenced here; this section also captures quality requirements of lesser importance whose partial achievement does not create high risks.[^arc42-section-10]

## Quality Requirements Overview

| Quality | Requirement | Principle |
| --- | --- | --- |
| Security | Agents cannot read the credential; a test proves it for each feature that touches credentials. | I |
| Reliability | Agent work survives failures; side-effect steps are idempotent. | II |
| Controllability | Real-time observe and steer at each depth of the agent tree. | V |
| Isolation | Default-deny sandboxes; all agent work runs in microVMs.[^owner-decisions] | IV |
| Efficiency | CPU and memory budgets per component; a regression beyond tolerance fails the build; idle agents hold no compute. | VI |
| Testability | Test-first; no live model calls by default. | VII |
| Portability | One artifact in each environment; configuration only. | VIII |
| Modifiability | Slices are independently deployable and extractable. | IX |

All rows come from the constitution.[^constitution]

## Budgets

The spec of each component defines its budgets: CPU and memory (idle and per active session),
control latency, and startup time. Budget numbers come from evals scored against a rubric; they
are not estimated. The bundle records no numbers until those specs exist.[^owner-decisions]
CI measures the budgets, and a regression beyond tolerance fails the build.
[^constitution]

## Quality Scenarios

Each response measure refers to the budget in the spec of the component.

| Quality | Stimulus | Response | Measure |
| --- | --- | --- | --- |
| Security | An agent with full tool access tries to read the credential. | The read fails; the credential is not in any output. | Test passes for each feature that touches credentials. |
| Reliability | A worker process stops during an agent step. | The work resumes from its last durable step; side effects do not repeat. | No lost or duplicated side effects. |
| Controllability | A user pauses an agent at depth 3 of the agent tree. | The agent pauses; the pause survives a worker restart. | Within the control-latency budget. |
| Efficiency | An agent is idle. | It holds no compute resources. | Idle CPU and memory within budget. |
| Portability | One build artifact is promoted from test to prod. | It runs without change; only configuration differs. | No rebuild between environments. |

The stimuli and responses come from the constitution principles.[^constitution]

[^arc42-section-10]: arc42 template (EN), section 10: Quality Requirements
[^constitution]: Project constitution v3.0.0
[^owner-decisions]: Owner decisions (session notes)
