---
type: Architecture Section
title: "2. Architecture Constraints"
description: "arc42 section 2: requirements that constrain the freedom of design, implementation, and development-process decisions."
tags: [arc42, architecture, arc42-section-02]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: arc42-section-2
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/02_architecture_constraints.adoc
    title: "arc42 template (EN), section 2: Architecture Constraints"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Technical Context)"
  - id: agents-md
    resource: "repository file AGENTS.md at commit 35623a2 (outside the bundle)"
    title: "Instructions for AI coding agents"
  - id: adr-0009
    resource: /architecture/decisions/adr-0009-repository-layout-and-naming.md
    title: "ADR-0009: Repository layout and naming"
  - id: no-sql-check
    resource: "repository file tools/checks/no-sql-in-code.sh at commit 35623a2 (outside the bundle)"
    title: "CI check: no SQL text in Rust code"
---

This section lists the constraints that limit design, implementation, and process decisions of
the framework.[^arc42-section-2]
Each constraint is fixed for the architects. A change needs a constitution amendment or an owner decision.

## Technical Constraints

| Constraint | Explanation |
| --- | --- |
| Durable-execution platform: Temporal | All agent work runs as Temporal executions.[^constitution-v3-0-1] |
| Model provider: Claude (Anthropic) | Runs call only Claude models.[^constitution-v3-0-1] |
| Isolation runtimes: containers and microVMs, including Kata Containers | Each agent action runs inside one of these boundaries.[^constitution-v3-0-1] |
| Twelve-Factor App for each deployable service | All configuration comes from the environment. Code does not branch on an environment name. One build artifact runs in each environment.[^constitution-v3-0-1] |
| No secrets in the repository (CWE-798) | Secrets come from Kubernetes Secrets that a person creates per environment.[^constitution-v3-0-1] |
| Bind parameters only (CWE-89) | Queries never concatenate input. A CI check rejects SQL text in Rust code.[^constitution-v3-0-1][^no-sql-check] |
| One node per environment: 8 CPU, about 15 GiB | Sizes the tracer bullet. One PostgreSQL server per environment hosts all databases.[^plan] |

## Organizational and Political Constraints

| Constraint | Explanation |
| --- | --- |
| Exactly three environments: dev, test, prod | Credentials, execution history, and data do not cross environments.[^constitution-v3-0-1] |
| Changes flow dev → test → prod | Prod runs only artifacts that passed test.[^constitution-v3-0-1] |
| Credential per environment | dev: the developer's own Claude subscription, for the developer's own use only. test and prod: one Anthropic API key per environment; subscription credentials are rejected.[^constitution-v3-0-1][^owner-requirements] |
| Own branding | The product does not present itself as Claude Code or as an Anthropic product.[^constitution-v3-0-1] |
| Constitution precedence | The constitution supersedes all other practices. An amendment needs a pull request, maintainer approval, and an architecture decision.[^constitution-v3-0-1] |

## Conventions

| Convention | Explanation |
| --- | --- |
| Spec-driven development (GitHub Spec Kit) | Each feature has a spec, a plan, and tasks. Each plan passes the Constitution Check.[^constitution-v3-0-1] |
| Test-first | Tests exist and fail before the implementation. Tests do not call a live model by default.[^constitution-v3-0-1] |
| Architecture documentation in OKF with arc42 | Decisions that affect a principle, a constraint, or a contract go into this bundle. The bundle passes the OKF validator.[^constitution-v3-0-1] |
| Repository layout | `services/`, `apps/`, `libs/`, `deploy/`, `tools/`; one Cargo project per Rust component, no root workspace.[^adr-0009][^plan] |
| Build commands in Taskfiles | CI calls the same `task` entries as local runs.[^agents-md] |
| Documentation style | ASD-STE100 Simplified Technical English, imperative voice.[^agents-md] |

[^arc42-section-2]: arc42 template (EN), section 2: Architecture Constraints
[^constitution-v3-0-1]: Project constitution v3.0.1
[^owner-requirements]: Owner requirements (session notes)
[^plan]: Implementation plan: Tracer Bullet (Technical Context)
[^agents-md]: Instructions for AI coding agents
[^adr-0009]: ADR-0009: Repository layout and naming
[^no-sql-check]: CI check: no SQL text in Rust code
