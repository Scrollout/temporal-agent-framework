---
type: Architecture Decision
title: "ADR-0001: Temporal for durable execution"
description: "Agent work runs as durable executions on Temporal (temporal.io)."
tags: [adr, temporal, durability]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: requirement to build the agent framework on Temporal (temporal.io); not stored in the repository"
    title: "Owner requirement 2026-12-08: Temporal as the durable-execution platform"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L21-L31"
    title: "constitution v3.0.0 principle II: durable execution, idempotent steps, safe changes"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Temporal for durable execution

Agent work runs as durable executions on Temporal (temporal.io).

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Agents run for a long time and fail in many ways. Agent work must survive failures and resume
from its last durable step.[^constitution]

## Considered Options

* Temporal as the durable-execution platform

## Decision Outcome

Chosen option: "Temporal as the durable-execution platform", because the project owner requires
it.[^owner-requirements]

The project uses Temporal as its durable-execution platform.[^owner-requirements]
The record of agent execution is in Temporal, not in process memory.[^constitution]

### Consequences

* Neutral, because each step with side effects must be safe to retry.
* Neutral, because a change to execution logic must not break running executions.[^constitution]

[^owner-requirements]: Owner requirement 2026-12-08: Temporal as the durable-execution platform
[^constitution]: constitution v3.0.0 principle II: durable execution, idempotent steps, safe changes
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
