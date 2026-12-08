---
type: Architecture Decision
title: "ADR-0002: Claude credential source per environment"
description: "dev uses the developer's own Claude subscription; test and prod use Anthropic API keys."
tags: [adr, credentials, environments]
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
  - id: claude-code-auth
    resource: "https://code.claude.com/docs/en/authentication"
    title: "Claude Code authentication"
---

dev uses the developer's own Claude subscription; test and prod use Anthropic API keys.

## Context

The project has three environments: dev, test, and prod.[^constitution]

## Decision

* dev: the developer's own Claude subscription, for the developer's own use only.
* test and prod: Anthropic API keys, one key per environment.
* test and prod reject subscription credentials.

The owner set this split.[^owner-requirements] The constitution records it.[^constitution]

## Consequences

* A long-lived subscription token for non-interactive use can be generated with
  `claude setup-token`.[^claude-code-auth]
* Credentials do not cross environments.[^constitution]

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^claude-code-auth]: Claude Code authentication
