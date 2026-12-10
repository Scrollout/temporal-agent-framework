---
type: Architecture Decision
title: "ADR-0010: Local full Temporal per developer in containers"
description: "Each developer runs a full Temporal service in containers on their machine, with the same type and version of backing services as test and prod."
tags: [adr, temporal, environments, twelve-factor]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:45:53Z" }
sources:
  - id: owner-decisions
    resource: "project owner, Claude Code session of 2026-12-08, after the first documentation commit: approved a full Temporal service per developer in containers; not stored in the repository"
    title: "Owner decision 2026-12-08: full Temporal per developer, in containers"
  - id: twelve-factor-x
    resource: "https://12factor.net/dev-prod-parity"
    title: "Twelve-Factor X: same backing services in all environments; no lightweight substitutes"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L84-L119"
    title: "constitution v3.0.0 principle VIII and Constraints: twelve factors; no history across environments"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: ADR-0010 to ADR-0015 accepted; not stored in the repository"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08 and 2026-12-11: ADR-0010 added as draft, then accepted"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev runs on k3s-apps through ArgoCD (supersedes where dev runs)"
---

# Local full Temporal per developer in containers

Each developer runs a full Temporal service in containers on their machine, with the same type and
version of backing services as test and prod.

**Status:** accepted, superseded in part by [ADR-0019](adr-0019-dev-on-k3s-apps-via-argocd.md) (2026-12-10) · **Date:** 2026-12-11 (proposed 2026-12-08) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

Each deployable service satisfies all twelve factors ([ADR-0005](adr-0005-twelve-factor-configuration.md)). Factor X asks for the same
type and version of backing services in all environments, and warns against lightweight
substitutes in development.[^twelve-factor-x] A lightweight Temporal dev server in dev would be
such a substitute. Risk 2 in [Risks and Technical Debts](../11-risks-and-technical-debt.md)
records this gap.

## Considered Options

* Full Temporal service per developer, in containers
* Lightweight Temporal dev server in dev

## Decision Outcome

Chosen option: "Full Temporal service per developer, in containers", because Factor X asks for the
same type and version of backing services in all environments.[^twelve-factor-x] The project
owner approved this option.[^owner-decisions]

* Each developer runs a full Temporal service locally in dev.
* The Temporal service and its backing services run in containers. They are not installed
  directly on the developer's host.
* The Temporal version and the type and version of its backing services are the same as in test
  and prod.

### Consequences

* Good, because dev keeps parity with test and prod for Temporal.[^twelve-factor-x]
* Bad, because each developer machine needs a container runtime and the resources for a full
  Temporal service.
* Good, because dev execution history stays on the developer's machine; it does not cross
  environments.[^constitution]

## Pros and Cons of the Options

### Lightweight Temporal dev server in dev

* Bad, because it is a lightweight substitute, and Factor X warns against lightweight substitutes
  in development.[^twelve-factor-x]

## More Information

The Temporal version and backing services are defined in
[ADR-0011](adr-0011-postgresql-and-pinned-versions.md).

**Superseded in part (2026-12-10).** The place where dev runs is superseded by
[ADR-0019](adr-0019-dev-on-k3s-apps-via-argocd.md): dev runs on the k3s-apps cluster through
ArgoCD, not in containers on each developer's machine.[^adr-0019] The rest of this decision stays
in force: dev uses a full Temporal service, not the dev server, with the same type and version of
backing services as test and prod.

[^owner-decisions]: Owner decision 2026-12-08: full Temporal per developer, in containers
[^twelve-factor-x]: Twelve-Factor X: same backing services in all environments; no lightweight substitutes
[^constitution]: constitution v3.0.0 principle VIII and Constraints: twelve factors; no history across environments
[^adr-0019]: ADR-0019: dev runs on k3s-apps through ArgoCD (supersedes where dev runs)
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^adr-log]: Bundle log 2026-12-08 and 2026-12-11: ADR-0010 added as draft, then accepted
