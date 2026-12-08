---
type: Architecture Section
title: "4. Solution Strategy"
description: "arc42 section 4: a short summary of the fundamental decisions and solution strategies that shape the architecture."
tags: [arc42, architecture, arc42-section-04]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:34:42Z" }
sources:
  - id: arc42-section-4
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/04_solution_strategy.adoc
    title: "arc42 template (EN), section 4: Solution Strategy"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
---

A short summary and explanation of the fundamental decisions and solution strategies that shape the system architecture: technology decisions, decisions about the top-level decomposition of the system, decisions on how to achieve key quality goals, and relevant organizational decisions.[^arc42-section-4]

## Content

The constitution sets these strategies.[^constitution] Each one has a decision record in
[Architecture Decisions](09-architecture-decisions.md).

| Goal | Strategy |
| --- | --- |
| Credential confidentiality | Zero-knowledge credential delegation: agents use the credential but cannot read it. |
| Durability | All agent work runs as durable executions on Temporal. |
| Multi-agent work | Agents cooperate only through handoff, transfer, and subagent primitives. |
| Isolation | All agent work runs in microVMs (including Kata Containers); containers only for framework services.[^owner-decisions] |
| Control | API first; UI and CLI are API clients with the same control capabilities. |
| Efficiency | Measurable CPU and memory budgets per component, checked in CI. |
| Evolution | Modular vertical slices that can move to their own repositories. |
| Portability across environments | Externalized configuration per the Twelve-Factor App. |

[^arc42-section-4]: arc42 template (EN), section 4: Solution Strategy
[^constitution]: Project constitution v3.0.0
[^owner-decisions]: Owner decisions (session notes)
