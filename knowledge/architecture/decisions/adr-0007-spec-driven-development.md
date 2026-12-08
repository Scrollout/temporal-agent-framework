---
type: Architecture Decision
title: "ADR-0007: Spec-driven development with GitHub Spec Kit"
description: "Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check."
tags: [adr, process, spec-kit]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: spec-kit
    resource: "https://github.com/github/spec-kit"
    title: "GitHub Spec Kit"
---

Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check.

## Context

The project uses GitHub Spec Kit.[^spec-kit]

## Decision

Each feature follows the Spec Kit workflow: specify, (clarify), plan, tasks, (analyze),
implement. Each plan passes the Constitution Check before research and after design.
[^constitution]

## Consequences

* A deviation from a principle is recorded in the Complexity Tracking of the plan.[^constitution]

[^constitution]: Project constitution v3.0.0
[^spec-kit]: GitHub Spec Kit
