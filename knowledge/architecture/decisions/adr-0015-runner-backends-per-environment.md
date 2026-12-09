---
type: Architecture Decision
title: "ADR-0015: Sandbox runner with two model backends"
description: "The sandbox runner is a TypeScript program with two backends selected by RUNNER_BACKEND: the Messages API in test and prod, and the Claude Agent SDK in dev, the only backend that works with the subscription token."
tags: [adr, runner, sandbox, credentials, environments]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T09:15:00Z" }
sources:
  - id: research-r3
    resource: "repository file specs/001-tracer-bullet/research.md, R3, at commit 363ceea (outside the bundle)"
    title: "Research R3: Agent runner inside the sandbox"
  - id: research-r4
    resource: "repository file specs/001-tracer-bullet/research.md, R4, at commit 363ceea (outside the bundle)"
    title: "Research R4: Credential delegation (zero knowledge)"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md, section 4 (runner contract), at commit 363ceea (outside the bundle)"
    title: "Internal contracts, section 4: runner"
  - id: runner-code
    resource: "repository directory services/agent-runtime/runner/ (src/config.ts, package.json) at commit 363ceea (outside the bundle)"
    title: "Runner source"
---

The sandbox runner is a TypeScript program with two backends selected by `RUNNER_BACKEND`: the
Messages API in test and prod, and the Claude Agent SDK in dev, the only backend that works with
the subscription token.

## Context

The runner must send only model requests, with no tools, and print only JSON lines.[^research-r3]
dev uses the developer's subscription token; test and prod use API keys
([ADR-0002](adr-0002-credentials-per-environment.md)). In a live check on 2026-12-09, plain
Messages API calls with the subscription token got `429 rate_limit_error`; the token is accepted
only for Claude Code traffic.[^research-r3] The runner must not imitate Claude Code to pass this
check.[^research-r3]

## Decision

* One process contract for both backends: environment in, JSON lines out.[^research-r3][^internal-contracts]
* `RUNNER_BACKEND` selects the backend and has no default.[^research-r3]
* `messages_api` (test, prod): `@anthropic-ai/sdk` 1.18.0, streaming, no tools, SDK retries 0 with
  the contract retry limit in the runner, run token only as `x-api-key`.[^research-r3][^runner-code]
* `agent_sdk` (dev): `@anthropic-ai/claude-agent-sdk`, pinned, no tools.[^research-r3][^runner-code]
* Both backends talk only to the credential broker, which holds the real credential
  ([ADR-0003](adr-0003-zero-knowledge-credential-delegation.md)).[^research-r4]

The project owner chose this split on 2026-12-09.[^research-r3]

## Consequences

* test and prod avoid the Agent SDK risks: built-in tools, extra requests, reading user
  configuration, and non-JSON output.[^research-r3]
* dev keeps working with the subscription token. The policy risk of routing that token through a
  broker stays open and accepted by the owner for dev; the fallback is a dev API key.[^research-r4]
* A later feature that needs tools, handoff, or subagents can move test and prod to the Agent SDK
  without changing the broker, the worker, or the UI. It must pass the same probe and request
  checks.[^research-r3]

## Alternatives

* Agent SDK in all environments: deferred to the feature that enables tools.[^research-r3]
* Dev API key instead of the subscription token: the fallback; not chosen by the owner.[^research-r3]
* Direct Messages API calls from Rust: rejected; the runner stays in TypeScript.[^research-r3]

[^research-r3]: Research R3: Agent runner inside the sandbox
[^research-r4]: Research R4: Credential delegation (zero knowledge)
[^internal-contracts]: Internal contracts, section 4: runner
[^runner-code]: Runner source
