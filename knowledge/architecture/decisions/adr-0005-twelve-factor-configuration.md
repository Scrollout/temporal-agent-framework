---
type: Architecture Decision
title: "ADR-0005: Twelve-Factor App and externalized configuration"
description: "Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded."
tags: [adr, configuration, twelve-factor]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: reusable code, nothing hardcoded, all twelve factors apply; not stored in the repository"
    title: "Owner requirement 2026-12-08: reusable code, no hardcoding, all twelve factors"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L84-L98"
    title: "constitution v3.0.0 principle VIII: externalized configuration, one artifact per environment"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Twelve-Factor App and externalized configuration

Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Code must be reusable. Values, data, queries, secrets, and names must not be hardcoded. All
twelve factors of the Twelve-Factor App apply.[^owner-requirements]

## Considered Options

* All twelve factors and externalized configuration

## Decision Outcome

Chosen option: "All twelve factors and externalized configuration", because the project owner
requires reusable code without hardcoded values, and all twelve factors.[^owner-requirements]

Each deployable service satisfies all twelve factors. Secrets,
environment-specific values, names, data, and queries are not hardcoded. Code does not branch on
an environment name. One build artifact runs in each environment.[^constitution]

### Consequences

* Neutral, because each difference in behaviour comes from its own configuration
  value.[^constitution]

[^owner-requirements]: Owner requirement 2026-12-08: reusable code, no hardcoding, all twelve factors
[^constitution]: constitution v3.0.0 principle VIII: externalized configuration, one artifact per environment
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
