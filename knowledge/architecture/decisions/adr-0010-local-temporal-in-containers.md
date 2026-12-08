---
type: Architecture Decision
title: "ADR-0010: Local full Temporal per developer in containers"
description: "Each developer runs a full Temporal service in containers on their machine, with the same type and version of backing services as test and prod."
tags: [adr, temporal, environments, twelve-factor]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:42:35Z" }
sources:
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: twelve-factor-x
    resource: "https://12factor.net/dev-prod-parity"
    title: "The Twelve-Factor App: X. Dev/prod parity"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
---

Each developer runs a full Temporal service in containers on their machine, with the same type and
version of backing services as test and prod.

## Context

Each deployable service satisfies all twelve factors.[^constitution] Factor X asks for the same
type and version of backing services in all environments, and warns against lightweight
substitutes in development.[^twelve-factor-x] A lightweight Temporal dev server in dev would be
such a substitute. Risk 2 in [Risks and Technical Debts](../11-risks-and-technical-debt.md)
records this gap.

## Decision

* Each developer runs a full Temporal service locally in dev.
* The Temporal service and its backing services run in containers. They are not installed
  directly on the developer's host.
* The Temporal version and the type and version of its backing services are the same as in test
  and prod.

The project owner approved this option.[^owner-decisions]

## Consequences

* Dev keeps parity with test and prod for Temporal.[^twelve-factor-x]
* Each developer machine needs a container runtime and the resources for a full Temporal service.
* Dev execution history stays on the developer's machine; it does not cross environments.
  [^constitution]
* The Temporal version and backing services are defined in
  [ADR-0011](adr-0011-postgresql-and-pinned-versions.md).

[^owner-decisions]: Owner decisions (session notes)
[^twelve-factor-x]: The Twelve-Factor App: X. Dev/prod parity
[^constitution]: Project constitution v3.0.0
