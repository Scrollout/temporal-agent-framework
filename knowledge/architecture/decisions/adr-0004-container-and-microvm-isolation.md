---
type: Architecture Decision
title: "ADR-0004: Container and microVM isolation"
description: "All agent actions run in microVMs, including Kata Containers; containers run only framework services."
tags: [adr, isolation, kata-containers]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: the framework runs in containers and microVMs, including Kata Containers; not stored in the repository"
    title: "Owner requirement 2026-12-08: containers and microVMs, including Kata"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L43-L52"
    title: "constitution v3.0.0 principle IV: isolation boundary, stronger boundary for higher risk"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: owner-decisions
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit: all agent work is higher-risk work, so all agent actions run in microVMs; not stored in the repository"
    title: "Owner decision 2026-12-08: all agent work is higher-risk; agent actions in microVMs"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Container and microVM isolation

All agent actions run in microVMs, including Kata Containers; containers run only framework services.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Agents execute actions that a model selects.[^constitution] The framework must run in
containers and microVMs, including Kata Containers.[^owner-requirements]

## Considered Options

* MicroVMs for all agent actions, containers only for framework services

## Decision Outcome

Chosen option: "MicroVMs for all agent actions, containers only for framework services", because
higher-risk work runs in the stronger boundary, and the project owner classifies all agent work as
higher-risk work.[^constitution] [^owner-decisions]

Each agent action runs inside an isolation boundary: a container or a microVM. Higher-risk work
runs in the stronger boundary. Sandboxes deny network access, privileges, and resources by
default. The same artifact runs in each supported boundary.[^constitution]

The project owner classifies all agent work as higher-risk work. All agent actions therefore run
in microVMs. Containers run only framework services.[^owner-decisions]

### Consequences

* Neutral, because "higher-risk work" means all agent work.[^owner-decisions]
* Bad, because each agent sandbox has the start-up and memory cost of a microVM; budgets in the
  specs must allow for it.

[^owner-requirements]: Owner requirement 2026-12-08: containers and microVMs, including Kata
[^constitution]: constitution v3.0.0 principle IV: isolation boundary, stronger boundary for higher risk
[^owner-decisions]: Owner decision 2026-12-08: all agent work is higher-risk; agent actions in microVMs
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
