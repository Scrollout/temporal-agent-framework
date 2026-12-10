---
type: Architecture Decision
title: "ADR-0015: Sandbox runner with two model backends"
description: "The sandbox runner is a TypeScript program with two backends selected by RUNNER_BACKEND: the Messages API in test and prod, and the Claude Agent SDK in dev, the only backend that works with the subscription token."
tags: [adr, runner, sandbox, credentials, environments]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:45:53Z" }
sources:
  - id: research-r3
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/363ceea8d4584c11e92a39f41da3e7b3013d42ef/specs/001-tracer-bullet/research.md?plain=1#L26-L93"
    title: "research.md R3 and R4: two backends by RUNNER_BACKEND; subscription token gets 429 on Messages API; broker holds the credential; dev subscription token is an accepted policy risk"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: runner-code
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/363ceea8d4584c11e92a39f41da3e7b3013d42ef/services/agent-runtime/runner"
    title: "runner src/config.ts and package.json: backends messages_api and agent_sdk, SDK pins"
    last_modified: "2026-12-09T03:41:16+02:00"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: accept ADR-0010 to ADR-0015 (not stored in the repository)"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: adr-log
    resource: /log.md
    title: "Bundle log: ADR-0015 proposed 2026-12-09, accepted 2026-12-11"
---

# Sandbox runner with two model backends

The sandbox runner is a TypeScript program with two backends selected by `RUNNER_BACKEND`: the
Messages API in test and prod, and the Claude Agent SDK in dev, the only backend that works with
the subscription token.

**Status:** accepted · **Date:** 2026-12-11 (proposed 2026-12-09) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

The runner must send only model requests, with no tools, and print only JSON lines.[^research-r3]
dev uses the developer's subscription token; test and prod use API keys
([ADR-0002](adr-0002-credentials-per-environment.md)). In a live check on 2026-12-09, plain
Messages API calls with the subscription token got `429 rate_limit_error`; the token is accepted
only for Claude Code traffic.[^research-r3] The runner must not imitate Claude Code to pass this
check.[^research-r3]

## Considered Options

* Two backends selected by `RUNNER_BACKEND`: Messages API in test and prod, Agent SDK in dev
* Agent SDK in all environments
* Dev API key instead of the subscription token
* Direct Messages API calls from Rust

## Decision Outcome

Chosen option: "Two backends selected by `RUNNER_BACKEND`: Messages API in test and prod, Agent
SDK in dev", because plain Messages API calls with the subscription token got
`429 rate_limit_error`, and the token is accepted only for Claude Code traffic.[^research-r3]

* One process contract for both backends: environment in, JSON lines out.[^research-r3]
* `RUNNER_BACKEND` selects the backend and has no default.[^research-r3]
* `messages_api` (test, prod): `@anthropic-ai/sdk` 1.18.0, streaming, no tools, SDK retries 0 with
  the contract retry limit in the runner, run token only as `x-api-key`.[^research-r3][^runner-code]
* `agent_sdk` (dev): `@anthropic-ai/claude-agent-sdk`, pinned, no tools.[^research-r3][^runner-code]
* Both backends talk only to the credential broker, which holds the real credential
  ([ADR-0003](adr-0003-zero-knowledge-credential-delegation.md)).[^research-r3]

The project owner chose this split on 2026-12-09.[^research-r3]

### Consequences

* Good, because test and prod avoid the Agent SDK risks: built-in tools, extra requests, reading
  user configuration, and non-JSON output.[^research-r3]
* Good, because dev keeps working with the subscription token.[^research-r3]
* Bad, because the policy risk of routing that token through a broker stays open and accepted by
  the owner for dev; the fallback is a dev API key.[^research-r3]
* Good, because a later feature that needs tools, handoff, or subagents can move test and prod to
  the Agent SDK without changing the broker, the worker, or the UI. It must pass the same probe
  and request checks.[^research-r3]

## Pros and Cons of the Options

### Agent SDK in all environments

Deferred to the feature that enables tools.[^research-r3]

### Dev API key instead of the subscription token

The fallback; not chosen by the owner.[^research-r3]

### Direct Messages API calls from Rust

Rejected; the runner stays in TypeScript.[^research-r3]

[^research-r3]: research.md R3 and R4: two backends by RUNNER_BACKEND; subscription token gets 429 on Messages API; broker holds the credential; dev subscription token is an accepted policy risk
[^runner-code]: runner src/config.ts and package.json: backends messages_api and agent_sdk, SDK pins
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^adr-log]: Bundle log: ADR-0015 proposed 2026-12-09, accepted 2026-12-11
