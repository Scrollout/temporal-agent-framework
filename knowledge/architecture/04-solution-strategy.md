---
type: Architecture Section
title: "4. Solution Strategy"
description: "arc42 section 4: a short summary of the fundamental decisions and solution strategies that shape the architecture."
tags: [arc42, architecture, arc42-section-04]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: arc42-section-4
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/04_solution_strategy.adoc
    title: "arc42 template (EN), section 4: Solution Strategy"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Summary, Technical Context, Complexity Tracking)"
  - id: evals
    resource: "repository file tools/evals/README.md at commit 35623a2 (outside the bundle)"
    title: "Evals: budget measurements"
---

This section summarizes the fundamental decisions that shape the framework, and the reason for
each one.[^arc42-section-4]
Each row links to the detail in a later section or in an [architecture decision](09-architecture-decisions.md).

## Technology Decisions

| Decision | Reason | Detail |
| --- | --- | --- |
| Temporal for all agent work | Constraint: durable execution. Recovery and an auditable timeline come from the platform.[^constitution-v3-0-1] | [ADR-0001](decisions/adr-0001-temporal-durable-execution.md) |
| Rust for services and the CLI; TypeScript for the sandbox runner and the UI | Low CPU and memory per service; the runner uses the Anthropic SDKs.[^plan] | [ADR-0015](decisions/adr-0015-runner-backends-per-environment.md) |
| TypeSpec contract first; generated clients for the UI and the CLI | One public API; the UI and the CLI cannot drift.[^plan][^constitution-v3-0-1] | [5](05-building-block-view.md) |
| PostgreSQL 16.6: one server per environment, one database per service | Fits one 8-CPU node. A service moves to its own server by a configuration change.[^plan] | [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md), [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md) |
| k3s in all environments; Kata (`kata-qemu-runtime-rs`) for sandboxes | Same distribution from dev to prod; microVM isolation per run.[^plan] | [ADR-0012](decisions/adr-0012-k3s-hosting-and-environment-mapping.md), [7](07-deployment-view.md) |

## Top-level Decomposition

* **Vertical slices.** Three services: control-api, agent-runtime, credential-broker. Each owns its data and publishes a versioned contract. No slice shares private code.[^constitution-v3-0-1][^plan]
* **API first.** The UI and the CLI are clients of the public API of control-api, with the same capabilities.[^constitution-v3-0-1]
* **Output path outside Temporal.** Run output goes through the database of control-api, not through workflow history. This keeps history small and lets clients reconnect.[^plan]

Detail: [Building Block View](05-building-block-view.md).

## Approach to the Quality Goals

| Quality goal | Strategy | Detail |
| --- | --- | --- |
| Credential confidentiality | Zero-knowledge delegation: only credential-broker holds the credential. A sandbox gets a short-lived run token. The broker swaps the token for the credential at egress.[^plan] | [ADR-0003](decisions/adr-0003-zero-knowledge-credential-delegation.md), [8](08-crosscutting-concepts.md) |
| Durability | A run is one Temporal workflow. Activities are idempotent and keyed by the run ID. The sandbox activity heartbeats its progress (`lastSeq`), so a retry reattaches to the same pod.[^plan] | [6](06-runtime-view.md) |
| Isolation | All agent work runs in microVMs; containers only for framework services. One Kata pod per run; default-deny network.[^owner-decisions][^plan] | [ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md) |
| Controllability | Stop is a durable Temporal signal. Live output streams over SSE.[^plan] | [6](06-runtime-view.md) |
| Efficiency | Budgets per component come from evals and a rubric. CI fails if a result exceeds a budget. The sandbox pod is deleted when the run ends.[^evals][^plan] | [10](10-quality-requirements.md) |

## Organizational Decisions

* Spec-driven development with GitHub Spec Kit.[^constitution-v3-0-1] See [ADR-0007](decisions/adr-0007-spec-driven-development.md).
* The first feature is a tracer bullet: the thinnest path through every framework layer.[^plan]
* Architecture documentation in OKF with the arc42 structure. See [ADR-0008](decisions/adr-0008-okf-arc42-documentation.md).
* Multi-agent composition (handoff, transfer, subagent) is a principle, but the tracer bullet does not use it.[^constitution-v3-0-1][^plan]

[^arc42-section-4]: arc42 template (EN), section 4: Solution Strategy
[^constitution-v3-0-1]: Project constitution v3.0.1
[^owner-decisions]: Owner decisions (session notes)
[^plan]: Implementation plan: Tracer Bullet (Summary, Technical Context, Complexity Tracking)
[^evals]: Evals: budget measurements
