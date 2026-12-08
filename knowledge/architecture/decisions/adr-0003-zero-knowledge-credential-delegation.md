---
type: Architecture Decision
title: "ADR-0003: Zero-knowledge credential delegation"
description: "Agents use the delegated credential but never have access to it in any form."
tags: [adr, credentials, security]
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
---

Agents use the delegated credential but never have access to it in any form.

## Context

Agent sessions must use and share the user's delegated credential without access to it.
[^owner-requirements]

## Decision

Agents, their tools, and their sandboxes cannot read the credential in any form, encrypted or not.
Many sessions may use one credential at the same time. Each use is scoped, limited, revocable,
and audited.[^constitution] The constitution marks this principle non-negotiable.[^constitution]

## Consequences

* Each feature that touches credentials includes a test that proves an agent cannot read them.
* The credential does not appear in prompts, tool results, logs, traces, or execution
  history.[^constitution]

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
