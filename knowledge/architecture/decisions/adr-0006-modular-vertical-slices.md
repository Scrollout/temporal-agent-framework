---
type: Architecture Decision
title: "ADR-0006: Modular vertical slices"
description: "The system is a set of vertical slices that can each move to their own repository."
tags: [adr, modularity, microservices]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: repository conventions support evolution into distributed microservices and a vertical architecture; not stored in the repository"
    title: "Owner requirement 2026-12-08: evolve into microservices and a vertical architecture"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L99-L107"
    title: "constitution v3.0.0 principle IX: modular vertical slices, versioned contracts"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Modular vertical slices

The system is a set of vertical slices that can each move to their own repository.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

The repository conventions must support evolution into distributed microservices and a vertical
architecture.[^owner-requirements]

## Considered Options

* Modular vertical slices

## Decision Outcome

Chosen option: "Modular vertical slices", because the repository conventions must support
evolution into distributed microservices and a vertical architecture.[^owner-requirements]

The system is a set of vertical slices. Each slice is one bounded context, buildable, testable,
and deployable on its own. Slices interact only through published, versioned contracts and do
not share private code, data stores, or execution queues.[^constitution]

### Consequences

* Good, because a slice can move to its own repository without code changes.[^constitution]

## More Information

The repository layout and naming are in [ADR-0009](adr-0009-repository-layout-and-naming.md).

[^owner-requirements]: Owner requirement 2026-12-08: evolve into microservices and a vertical architecture
[^constitution]: constitution v3.0.0 principle IX: modular vertical slices, versioned contracts
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
