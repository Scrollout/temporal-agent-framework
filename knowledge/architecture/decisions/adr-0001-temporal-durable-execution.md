---
type: Architecture Decision
title: "ADR-0001: Temporal for durable execution"
description: "Agent work runs as durable executions on Temporal (temporal.io)."
tags: [adr, temporal, durability]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: temporal
    resource: "https://temporal.io/"
    title: "Temporal"
---

Agent work runs as durable executions on Temporal (temporal.io).

## Context

Agents run for a long time and fail in many ways. Agent work must survive failures and resume
from its last durable step.[^constitution]

## Decision

The project uses Temporal as its durable-execution platform.[^owner-requirements] [^temporal]
The record of agent execution is in Temporal, not in process memory.[^constitution]

## Consequences

* Each step with side effects must be safe to retry.
* A change to execution logic must not break running executions.[^constitution]

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^temporal]: Temporal
