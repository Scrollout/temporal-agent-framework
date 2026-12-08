---
type: Architecture Section
title: "7. Deployment View"
description: "arc42 section 7: the technical infrastructure that executes the system and the mapping of building blocks onto it."
tags: [arc42, architecture, arc42-section-07]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:56:27Z" }
sources:
  - id: arc42-section-7
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/07_deployment_view.adoc
    title: "arc42 template (EN), section 7: Deployment View"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
---

The deployment view describes the technical infrastructure used to execute the system (environments, computers, processors, channels, net topologies, and other infrastructure elements) and the mapping of software building blocks to those infrastructure elements. When the system runs in several environments, such as development, test, and production, document all relevant environments.[^arc42-section-7]

## Infrastructure Level 1

There are exactly three environments: dev, test, and prod. Credentials, execution history, and
data do not cross environments. Changes flow dev → test → prod, and prod runs only artifacts that
passed test.[^constitution]

| Element | dev | test | prod |
| --- | --- | --- | --- |
| Host | Developer machine | k3s-ci (Hyper-V VM) | k3s-apps (Hyper-V VM) |
| Orchestrator | k3s in a dedicated WSL2 distro | k3s | k3s |
| Deployment | Local | ArgoCD (from k3s-apps) | ArgoCD |
| Temporal Service | Full Temporal service in containers on the developer machine | Temporal service | Temporal service |
| Temporal backing services | PostgreSQL (persistence and visibility), in containers | PostgreSQL | PostgreSQL |
| Framework services | Containers | Containers | Containers |
| Agent sandboxes | MicroVMs, including Kata Containers | Kata runtime class | Kata runtime class |
| Claude credential | Developer's own subscription | Anthropic API key (test) | Anthropic API key (prod) |

Sources for the rows:

* Temporal in containers per developer: [ADR-0010](decisions/adr-0010-local-temporal-in-containers.md).
* PostgreSQL and pinned versions: [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md).
* Containers and microVMs: [ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md).
* Credentials: [ADR-0002](decisions/adr-0002-credentials-per-environment.md).

* Hosts, orchestrator, and deployment: [ADR-0012](decisions/adr-0012-k3s-hosting-and-environment-mapping.md).[^owner-decisions]

## Infrastructure Level 2

### Version parity

The Temporal Server version and the PostgreSQL version are pinned in one versioned configuration
file. Dev containers, test, and prod read the same file.[^owner-decisions] Pins: Temporal Server
v1.32.3 and PostgreSQL 16.6
([ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md)).

### Deployment artifacts in the repository

Platform deployment (Temporal, networking, runtimes per environment) is in the root `deploy/`
directory. Each service has its own `deploy/` directory with a base and one overlay per
environment ([ADR-0009](decisions/adr-0009-repository-layout-and-naming.md)).[^owner-decisions]

### Configuration

One build artifact runs in each environment. Each difference between environments comes from a
configuration value, not from a branch on the environment name.[^constitution]

[^arc42-section-7]: arc42 template (EN), section 7: Deployment View
[^constitution]: Project constitution v3.0.0
[^owner-decisions]: Owner decisions (session notes)
