---
type: Architecture Section
title: "1. Introduction and Goals"
description: "arc42 section 1: the requirements, top quality goals, and stakeholders that drive the architecture."
tags: [arc42, architecture, arc42-section-01]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08: business goal (Claude agents on Temporal with a delegated credential they never see) and the long-term capabilities (not stored in the repository)"
    title: "Owner requirements 2026-12-08: business goal and long-term capabilities"
  - id: constitution-v3-0-1
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md
    title: "Constitution v3.0.1: nine principles, principle I NON-NEGOTIABLE, component definition"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: spec
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/spec.md
    title: "spec.md (Draft, 2026-12-08): tracer-bullet scope, FR-001 to FR-014, success criteria"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: service-yaml
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services
    title: "services/*/service.yaml: owner Scrollout for each service"
    last_modified: "2026-12-10T10:17:14+02:00"
  - id: agents-md
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/AGENTS.md?plain=1#L87-L94"
    title: "AGENTS.md Knowledge base: agents use the OKF skills on knowledge/"
    last_modified: "2026-12-10T10:17:14+02:00"
---

This section states what the Temporal Agent Framework must do, its top quality goals, and who
needs this documentation.
It covers the long-term goals and the scope built so far: the tracer bullet `001-tracer-bullet`.

## Requirements Overview

**Business goal.** Build an AI agent framework for Claude on Temporal (temporal.io).
Agents use a credential that the user delegates. Agents never have access to that credential.[^owner-requirements]

**Long-term capabilities** (owner requirements; not all built):[^owner-requirements]

* Claude agents that use a credential which the user delegates to the framework.
* Built-in tools for agents.
* Handoff between agents, transfer of tasks to multiple agents, and subagents.
* Agent execution in containers and in microVMs, including Kata Containers.
* Real-time control of agents by the user through a UI, a CLI, and an API.
* A stack that is highly optimized for CPU and memory use.
* Agent sessions that use and share the delegated credential without access to it.

The constitution v3.0.1 turns these requirements into nine principles.[^constitution-v3-0-1]

**Built scope: tracer bullet.** A run is one prompt from the user and one streamed answer from
the model. It uses no tools, no handoff, no transfer, and no subagents.[^spec]

| Use case | Requirements |
| --- | --- |
| Start a run from the UI or the CLI; see the answer live | FR-001 to FR-003 |
| Stop a running run; the output so far stays | FR-004, FR-005 |
| List runs (newest first); open a run by list or by ID | FR-007, FR-007a |
| Limit the number of running runs per environment | FR-007b |
| Use the same actions from the UI and the CLI; CLI has machine-readable output | FR-008, FR-009 |
| A run survives a restart of the component that executes it | FR-010 |
| Each run executes in an isolated sandbox that cannot read the credential | FR-011 to FR-014 |

Full requirements: `specs/001-tracer-bullet/spec.md`, status Draft, created 2026-12-08.[^spec]
The tracer bullet serves a single user without sign-in.[^spec]

## Quality Goals

| Priority | Quality goal | Concrete scenario |
| --- | --- | --- |
| 1 | **Credential confidentiality** | Code inside the sandbox tries to read the credential. It finds nothing. A search of output, logs, traces, and stored history finds 0 occurrences.[^spec] |
| 2 | **Durability** | The worker that executes a run restarts during the run. The run reaches a final state; no run stays `running`.[^spec] |
| 3 | **Isolation** | Each run executes in its own sandbox. The sandbox denies network, privileges, and resources, except the path to the model.[^spec] |
| 4 | **Controllability** | A user stops a streaming run. 0 further output parts appear, within the control-latency budget.[^spec] |
| 5 | **Efficiency** | No run is running. The system holds no per-run compute; idle CPU and memory stay within budget.[^spec] |

* Priority 1 is the only principle that the constitution marks NON-NEGOTIABLE.[^constitution-v3-0-1]
* **Assumption:** priorities 2 to 5 follow the order of the constitution principles (II, IV, V, VI).
  The owner has not ranked them yet.[^constitution-v3-0-1]
* A component is a deployable framework service or the sandbox runner, not the UI or the CLI.[^constitution-v3-0-1]

The measures and the other quality requirements are in [Quality Requirements](10-quality-requirements.md).

## Stakeholders

| Role/Name | Contact | Expectations of the architecture documentation |
| --- | --- | --- |
| Project owner and maintainer | Not recorded | Sections 1, 2, 4, 9, 11: goals, constraints, and decisions to approve; risks to accept. Approves constitution amendments.[^constitution-v3-0-1] |
| Service owner | Scrollout (the `owner` of each `service.yaml`)[^service-yaml] | Sections 5, 7, 10: blocks, deployment, and budgets of each service. |
| Developer | Not recorded | Sections 5, 6, 8: building blocks, runtime scenarios, and shared concepts to implement correctly. |
| Operator | Not recorded | Sections 7, 8: environments, network rules, secrets, and telemetry to run the system. |
| AI coding agent | `AGENTS.md` | Reads and updates this bundle with the OKF skills; needs facts that match the code.[^agents-md] |
| User | Not recorded | No documentation need. Expects a stable UI, CLI, and API to start, follow, and stop runs. |

Named people and contact details are not recorded yet.

[^owner-requirements]: Owner requirements 2026-12-08: business goal and long-term capabilities
[^constitution-v3-0-1]: Constitution v3.0.1: nine principles, principle I NON-NEGOTIABLE, component definition
[^spec]: spec.md (Draft, 2026-12-08): tracer-bullet scope, FR-001 to FR-014, success criteria
[^service-yaml]: services/*/service.yaml: owner Scrollout for each service
[^agents-md]: AGENTS.md Knowledge base: agents use the OKF skills on knowledge/
