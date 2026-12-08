---
type: Architecture Decision
title: "ADR-0009: Repository layout and naming"
description: "A monorepo of vertical slices under services/, with shared technical code in libs/ and API clients in apps/."
tags: [adr, repository, naming, modularity]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:48:46Z" }
sources:
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
---

A monorepo of vertical slices under services/, with shared technical code in libs/ and API clients
in apps/.

## Context

The system is a set of vertical slices that can each move to their own repository
([ADR-0006](adr-0006-modular-vertical-slices.md)).[^constitution]

## Decision

The layout and naming below come from the extracted constitution detail.[^constitution-extract]
The project owner approved them.[^owner-decisions]

```text
/
├── AGENTS.md, CLAUDE.md           # agent guidance (CLAUDE.md imports AGENTS.md)
├── .specify/, .claude/            # Spec Kit and agent tooling
├── knowledge/                     # OKF bundle: arc42 architecture + decisions
├── specs/<NNN>-<slug>/            # Spec Kit feature artifacts (spec, plan, tasks, contracts)
├── services/<service>/            # one vertical slice = one independently deployable service
│   ├── service.yaml               # manifest: owner, purpose, task queues, Nexus endpoints,
│   │                              #   API versions, CPU/RAM budgets, dependencies
│   ├── api/v<N>/                  # the published contract of the slice (e.g. protobuf/OpenAPI)
│   ├── cmd/<binary>/              # process entry points (workers, servers)
│   ├── internal/                  # private code: domain/, workflows/, activities/, adapters/
│   ├── tests/                     # contract/, integration/, replay/, bench/
│   ├── deploy/                    # base/ + overlays/{dev,test,prod}/
│   ├── CHANGELOG.md
│   └── README.md
├── libs/<lib>/                    # shared technical libraries only (no domain logic)
├── apps/<app>/                    # API clients: ui/, cli/
├── deploy/                        # platform: Temporal, networking, runtimes per environment
│   └── environments/{dev,test,prod}/
└── tools/                         # repository tooling and CI scripts
```

* Directory and file names: lowercase kebab-case, without spaces.
* A service name is a bounded-context noun, e.g. `credential-broker`, `agent-runtime`,
  `control-api`, `sandbox-manager`.
* Environment names: exactly `dev`, `test`, and `prod`.
* A service depends only on `libs/` and on published contracts of other services
  (`api/v<N>/`); `libs/` contains no domain logic; `apps/` depends only on published contracts.
* A breaking contract change adds a new `api/v<N+1>/` directory next to the previous version.
* Temporal namespace pattern: `<project>-<env>`; task queues, workflow types, and activity types
  start with `<service>.`, e.g. `agent-runtime.sessions`.
* Each service has its deployment in its own `deploy/` directory with one overlay per environment.

## Consequences

* CI checks import boundaries and builds each service on its own.[^constitution-extract]
* Names in the patterns come from configuration, not from code literals.[^constitution]

[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^constitution]: Project constitution v3.0.0
[^owner-decisions]: Owner decisions (session notes)
