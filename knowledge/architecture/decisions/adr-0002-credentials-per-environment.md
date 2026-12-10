---
type: Architecture Decision
title: "ADR-0002: Claude credential source per environment"
description: "dev uses the developer's own Claude subscription; test and prod use Anthropic API keys."
tags: [adr, credentials, environments]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: owner-requirements
    resource: "project owner, Claude Code session of 2026-12-08: Claude subscription in dev, Anthropic API keys in test and prod; not stored in the repository"
    title: "Owner requirement 2026-12-08: subscription in dev, API keys in test and prod"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L114-L119"
    title: "constitution v3.0.0 Constraints: three environments, credential source per environment"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: claude-code-auth
    resource: "https://code.claude.com/docs/en/authentication"
    title: "Claude Code authentication: claude setup-token makes a long-lived token"
  - id: legal-credential-use
    resource: "https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use"
    title: "Claude Code legal: no intermediating Claude.ai credentials or routing plan credentials"
  - id: owner-decisions
    resource: "project owner, Claude Code session of 2026-12-08: accepts the terms risk of the subscription token in dev only; fallback a dev API key; not stored in the repository"
    title: "Owner decision 2026-12-08: accept the terms risk for dev only"
  - id: token-proxy-test
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/384595777df269809db2053b27c8d4ca912a20d9/specs/001-tracer-bullet/research.md?plain=1#L45-L52"
    title: "research.md R4, T010 result 2026-12-08: subscription token passes a header-swapping proxy"
    last_modified: "2026-12-08T21:21:15+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Claude credential source per environment

dev uses the developer's own Claude subscription; test and prod use Anthropic API keys.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

The project has three environments: dev, test, and prod.[^constitution]

## Considered Options

* Claude subscription in dev, Anthropic API keys in test and prod

## Decision Outcome

Chosen option: "Claude subscription in dev, Anthropic API keys in test and prod", because the
project owner set this split.[^owner-requirements] The constitution records it.[^constitution]

* dev: the developer's own Claude subscription, for the developer's own use only.
* test and prod: Anthropic API keys, one key per environment.
* test and prod reject subscription credentials.

### Consequences

* Neutral, because a long-lived subscription token for non-interactive use can be generated with
  `claude setup-token`.[^claude-code-auth]
* Good, because credentials do not cross environments.[^constitution]
* Neutral, because a subscription token works through a header-swapping proxy: the proxy removes
  the sandbox token and adds `Authorization: Bearer <token>`.[^token-proxy-test]
* Bad, because Anthropic's terms state that developers "may not collect, store, or intermediate
  Claude.ai credentials or session tokens" and must not "route requests through Free, Pro, Max, or
  Ultra plan credentials on behalf of their users".[^legal-credential-use] The credential broker
  stores and forwards the dev token. The project owner accepts this risk for dev
  only.[^owner-decisions] Fallback: a dev API key.

[^owner-requirements]: Owner requirement 2026-12-08: subscription in dev, API keys in test and prod
[^constitution]: constitution v3.0.0 Constraints: three environments, credential source per environment
[^claude-code-auth]: Claude Code authentication: claude setup-token makes a long-lived token
[^legal-credential-use]: Claude Code legal: no intermediating Claude.ai credentials or routing plan credentials
[^owner-decisions]: Owner decision 2026-12-08: accept the terms risk for dev only
[^token-proxy-test]: research.md R4, T010 result 2026-12-08: subscription token passes a header-swapping proxy
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
