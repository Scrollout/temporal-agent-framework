---
type: Architecture Section
title: "2. Architecture Constraints"
description: "arc42 section 2: requirements that constrain the freedom of design, implementation, and development-process decisions."
tags: [arc42, architecture, arc42-section-02]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: constitution-v3-0-1
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md
    title: "Constitution v3.0.1: platform, environment, credential, workflow, governance rules"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: plan
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/plan.md
    title: "plan.md Technical Context and Structure Decision: one 8-CPU node, ADR-0009 layout"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: agents-md
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/AGENTS.md
    title: "AGENTS.md Build/test and Voice sections: Taskfiles for CI, ASD-STE100 style"
    last_modified: "2026-12-10T10:17:14+02:00"
  - id: adr-0009
    resource: "/architecture/decisions/adr-0009-repository-layout-and-naming.md"
    title: "ADR-0009: services/, apps/, libs/ layout; one Cargo project per component"
---

This section lists the constraints that limit design, implementation, and process decisions of
the framework.
Each constraint is fixed for the architects. A change needs a constitution amendment or an owner decision.

## Technical Constraints

| Constraint | Explanation |
| --- | --- |
| Durable-execution platform: Temporal | All agent work runs as Temporal executions.[^constitution-v3-0-1] |
| Model provider: Claude (Anthropic) | Runs call only Claude models.[^constitution-v3-0-1] |
| Isolation runtimes: containers and microVMs, including Kata Containers | Each agent action runs inside one of these boundaries.[^constitution-v3-0-1] |
| Twelve-Factor App for each deployable service | All configuration comes from the environment. Code does not branch on an environment name. One build artifact runs in each environment.[^constitution-v3-0-1] |
| No secrets in the repository (CWE-798) | Secrets come from Kubernetes Secrets that a person creates per environment.[^constitution-v3-0-1] |
| Bind parameters only (CWE-89) | Queries never concatenate input. A CI check rejects SQL text in Rust code ([Crosscutting Concepts](08-crosscutting-concepts.md)).[^constitution-v3-0-1] |
| One node per environment: 8 CPU, about 15 GiB | Sizes the tracer bullet. One PostgreSQL server per environment hosts all databases.[^plan] |

## Organizational and Political Constraints

| Constraint | Explanation |
| --- | --- |
| Exactly three environments: dev, test, prod | Credentials, execution history, and data do not cross environments.[^constitution-v3-0-1] |
| Changes flow dev → test → prod | Prod runs only artifacts that passed test.[^constitution-v3-0-1] |
| Credential per environment | dev: the developer's own Claude subscription, for the developer's own use only. test and prod: one Anthropic API key per environment; subscription credentials are rejected.[^constitution-v3-0-1] |
| Own branding | The product does not present itself as Claude Code or as an Anthropic product.[^constitution-v3-0-1] |
| Constitution precedence | The constitution supersedes all other practices. An amendment needs a pull request, maintainer approval, and an architecture decision.[^constitution-v3-0-1] |

## Conventions

| Convention | Explanation |
| --- | --- |
| Spec-driven development (GitHub Spec Kit) | Each feature has a spec, a plan, and tasks. Each plan passes the Constitution Check.[^constitution-v3-0-1] |
| Test-first | Tests exist and fail before the implementation. Tests do not call a live model by default.[^constitution-v3-0-1] |
| Architecture documentation in OKF with arc42 | Decisions that affect a principle, a constraint, or a contract go into this bundle. The bundle passes the OKF validator.[^constitution-v3-0-1] |
| Repository layout | `services/`, `apps/`, `libs/`, `deploy/`, `tools/`; one Cargo project per Rust component, no root workspace.[^adr-0009] |
| Build commands in Taskfiles | CI calls the same `task` entries as local runs.[^agents-md] |
| Documentation style | ASD-STE100 Simplified Technical English, imperative voice.[^agents-md] |

[^constitution-v3-0-1]: Constitution v3.0.1: platform, environment, credential, workflow, governance rules
[^plan]: plan.md Technical Context and Structure Decision: one 8-CPU node, ADR-0009 layout
[^agents-md]: AGENTS.md Build/test and Voice sections: Taskfiles for CI, ASD-STE100 style
[^adr-0009]: ADR-0009: services/, apps/, libs/ layout; one Cargo project per component
