---
type: Architecture Decision
title: "ADR-0009: Repository layout and naming"
description: "A monorepo of vertical slices under services/, with shared technical code in libs/ and API clients in apps/."
tags: [adr, repository, naming, modularity]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:59:12Z" }
sources:
  - id: constitution-extract
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/specs/_backlog/constitution-extract.md?plain=1#L317-L384"
    title: "constitution draft v2.1.0 extract (not in force): repository layout, naming, CI checks"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L84-L107"
    title: "constitution v3.0.0 principles VIII and IX: names not hardcoded; vertical slices"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: owner-decisions
    resource: "project owner, Claude Code session of 2026-12-08, after the first documentation commit: approved the repository layout and naming of ADR-0009; not stored in the repository"
    title: "Owner decision 2026-12-08: repository layout and naming approved"
  - id: owner-reasons
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: confirmed the reasons for ADR-0008, ADR-0009, ADR-0012, and ADR-0019 (not stored in the repository)"
    title: "Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0009 added as draft, then approved"
---

# Repository layout and naming

A monorepo of vertical slices under services/, with shared technical code in libs/ and API clients
in apps/.

**Status:** accepted · **Date:** 2026-12-08 (proposed 2026-12-08) · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

The system is a set of vertical slices that can each move to their own repository
([ADR-0006](adr-0006-modular-vertical-slices.md)).[^constitution]

## Considered Options

* Monorepo of vertical slices under `services/`, shared libraries in `libs/`, API clients in `apps/`

## Decision Outcome

Chosen option: "Monorepo of vertical slices under `services/`, shared libraries in `libs/`, API
clients in `apps/`", because Principle IX requires each slice to be buildable, testable, and
deployable on its own, and movable to its own repository without code changes;[^constitution] one
folder per slice keeps that boundary visible.[^owner-reasons]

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

### Consequences

* Neutral, because names in the patterns come from configuration, not from code
  literals.[^constitution]

### Confirmation

CI checks import boundaries and builds each service on its own.[^constitution-extract]

[^constitution-extract]: constitution draft v2.1.0 extract (not in force): repository layout, naming, CI checks
[^constitution]: constitution v3.0.0 principles VIII and IX: names not hardcoded; vertical slices
[^owner-decisions]: Owner decision 2026-12-08: repository layout and naming approved
[^owner-reasons]: Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed
[^adr-log]: Bundle log 2026-12-08: ADR-0009 added as draft, then approved
