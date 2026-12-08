---
type: Architecture Decision
title: "ADR-0005: Twelve-Factor App and externalized configuration"
description: "Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded."
tags: [adr, configuration, twelve-factor]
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
  - id: twelve-factor
    resource: "https://12factor.net/"
    title: "The Twelve-Factor App"
---

Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded.

## Context

Code must be reusable. Values, data, queries, secrets, and names must not be hardcoded. All
twelve factors of the Twelve-Factor App apply.[^owner-requirements]

## Decision

Each deployable service satisfies all twelve factors.[^twelve-factor] Secrets,
environment-specific values, names, data, and queries are not hardcoded. Code does not branch on
an environment name. One build artifact runs in each environment.[^constitution]

## Consequences

* Each difference in behaviour comes from its own configuration value.[^constitution]

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^twelve-factor]: The Twelve-Factor App
