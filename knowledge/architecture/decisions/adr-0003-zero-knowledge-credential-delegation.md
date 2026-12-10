---
type: Architecture Decision
title: "ADR-0003: Zero-knowledge credential delegation"
description: "Agents use the delegated credential but never have access to it in any form."
tags: [adr, credentials, security]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: agent sessions use and share the delegated credential without access to it; not stored in the repository"
    title: "Owner requirement 2026-12-08: use and share the credential without access"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L5-L18"
    title: "constitution v3.0.0 principle I (NON-NEGOTIABLE): zero-knowledge credential delegation"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Zero-knowledge credential delegation

Agents use the delegated credential but never have access to it in any form.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Agent sessions must use and share the user's delegated credential without access to it.
[^owner-requirements]

## Considered Options

* Zero-knowledge credential delegation

## Decision Outcome

Chosen option: "Zero-knowledge credential delegation", because agent sessions must use and share
the user's delegated credential without access to it.[^owner-requirements]

Agents, their tools, and their sandboxes cannot read the credential in any form, encrypted or not.
Many sessions may use one credential at the same time. Each use is scoped, limited, revocable,
and audited.[^constitution] The constitution marks this principle non-negotiable.[^constitution]

### Consequences

* Good, because the credential does not appear in prompts, tool results, logs, traces, or
  execution history.[^constitution]

### Confirmation

Each feature that touches credentials includes a test that proves an agent cannot read them.

[^owner-requirements]: Owner requirement 2026-12-08: use and share the credential without access
[^constitution]: constitution v3.0.0 principle I (NON-NEGOTIABLE): zero-knowledge credential delegation
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
