---
type: Architecture Decision
title: "ADR-0004: Container and microVM isolation"
description: "All agent actions run in microVMs, including Kata Containers; containers run only framework services."
tags: [adr, isolation, kata-containers]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:34:42Z" }
sources:
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
---

All agent actions run in microVMs, including Kata Containers; containers run only framework services.

## Context

Agents execute actions that a model selects.[^constitution] The framework must run in
containers and microVMs, including Kata Containers.[^owner-requirements]

## Decision

Each agent action runs inside an isolation boundary: a container or a microVM. Higher-risk work
runs in the stronger boundary. Sandboxes deny network access, privileges, and resources by
default. The same artifact runs in each supported boundary.[^constitution]

The project owner classifies all agent work as higher-risk work. All agent actions therefore run
in microVMs. Containers run only framework services.[^owner-decisions]

## Consequences

* "Higher-risk work" means all agent work.[^owner-decisions]
* Each agent sandbox has the start-up and memory cost of a microVM; budgets in the specs must
  allow for it.

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^owner-decisions]: Owner decisions (session notes)
