---
type: Architecture Decision
title: "ADR-0006: Modular vertical slices"
description: "The system is a set of vertical slices that can each move to their own repository."
tags: [adr, modularity, microservices]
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
---

The system is a set of vertical slices that can each move to their own repository.

## Context

The repository conventions must support evolution into distributed microservices and a vertical
architecture.[^owner-requirements]

## Decision

The system is a set of vertical slices. Each slice is one bounded context, buildable, testable,
and deployable on its own. Slices interact only through published, versioned contracts and do
not share private code, data stores, or execution queues.[^constitution]

## Consequences

* A slice can move to its own repository without code changes.[^constitution]
* The repository layout and naming are in
  [ADR-0009](adr-0009-repository-layout-and-naming.md) (draft).

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
