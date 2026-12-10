---
type: Architecture Decision
title: "ADR-0002: Claude credential source per environment"
description: "dev uses the developer's own Claude subscription; test and prod use Anthropic API keys."
tags: [adr, credentials, environments]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T22:30:00Z" }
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
  - id: legal-credential-use
    resource: "https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use"
    title: "Claude Code legal and compliance: authentication and credential use"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: token-proxy-test
    resource: "repository file specs/001-tracer-bullet/research.md, R4 result of task T010, 2026-12-08 (outside the bundle)"
    title: "Subscription token through a proxy: T010 result, 2026-12-08"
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
* A subscription token works through a header-swapping proxy: the proxy removes the sandbox
  token and adds `Authorization: Bearer <token>`.[^token-proxy-test]
* Anthropic's terms state that developers "may not collect, store, or intermediate Claude.ai
  credentials or session tokens" and must not "route requests through Free, Pro, Max, or Ultra
  plan credentials on behalf of their users".[^legal-credential-use] The credential broker
  stores and forwards the dev token. The project owner accepts this risk for dev
  only.[^owner-decisions] Fallback: a dev API key.

[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^claude-code-auth]: Claude Code authentication
[^legal-credential-use]: Claude Code legal and compliance: authentication and credential use
[^owner-decisions]: Owner decisions (session notes)
[^token-proxy-test]: Subscription token through a proxy: T010 result, 2026-12-08
