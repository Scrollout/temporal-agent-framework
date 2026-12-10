---
type: Architecture Decision
title: "ADR-0007: Spec-driven development with GitHub Spec Kit"
description: "Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check."
tags: [adr, process, spec-kit]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L123-L135"
    title: "constitution v3.0.0 Development Workflow: Spec Kit steps, Constitution Check, Complexity Tracking"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: spec-kit
    resource: "https://github.com/github/spec-kit/tree/76fb72f9447a0c5b2cb2cf0b9b8cac93042f9281"
    title: "GitHub Spec Kit 1.4.9.dev0 (version installed 2026-12-08): spec-driven workflow"
    last_modified: "2026-12-08T14:49:39Z"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Spec-driven development with GitHub Spec Kit

Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

The project uses GitHub Spec Kit.[^spec-kit]

## Considered Options

* Spec Kit workflow with the Constitution Check

## Decision Outcome

Chosen option: "Spec Kit workflow with the Constitution Check", because the project uses GitHub
Spec Kit.[^spec-kit]

Each feature follows the Spec Kit workflow: specify, (clarify), plan, tasks, (analyze),
implement. Each plan passes the Constitution Check before research and after design.
[^constitution]

### Consequences

* Neutral, because a deviation from a principle is recorded in the Complexity Tracking of the
  plan.[^constitution]

[^constitution]: constitution v3.0.0 Development Workflow: Spec Kit steps, Constitution Check, Complexity Tracking
[^spec-kit]: GitHub Spec Kit 1.4.9.dev0 (version installed 2026-12-08): spec-driven workflow
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
