---
type: Architecture Decision
title: "ADR-0008: Architecture documentation in OKF with arc42"
description: "Architecture documentation is an OKF bundle structured by the arc42 template."
tags: [adr, documentation, okf, arc42]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:59:12Z" }
sources:
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L123-L150"
    title: "constitution v3.0.0 Development Workflow and Amendments: decisions in the OKF bundle"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: okf-spec
    resource: "https://github.com/open-knowledge-format/open-knowledge-format/blob/527e81aff55992be21507e97004286789126f88c/SPEC.md"
    title: "OKF SPEC.md v0.3 (commit 527e81a, pinned by the okf skills): bundle format"
    last_modified: "2026-11-18T17:00:25Z"
  - id: owner-reasons
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: confirmed the reasons for ADR-0008, ADR-0009, ADR-0012, and ADR-0019 (not stored in the repository)"
    title: "Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals"
---

# Architecture documentation in OKF with arc42

Architecture documentation is an OKF bundle structured by the arc42 template.

**Status:** proposed · **Date:** 2026-12-08 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

Architecture decisions that affect a principle, a constraint, or a contract must be recorded.
[^constitution]

## Considered Options

* OKF bundle with the arc42 structure

## Decision Outcome

Chosen option: "OKF bundle with the arc42 structure", because the constitution requires each
decision that affects a principle, a constraint, or a contract to be recorded in the OKF bundle and
checked by the OKF validator,[^constitution] and arc42 gives that bundle a known structure of 12
sections.[^owner-reasons]

Architecture documentation is an Open Knowledge Format bundle in `knowledge/`.[^okf-spec] It
follows the arc42 structure. The `okf-generate` skill writes it, the `okf-consume` skill
reads it, and the bundle passes the OKF validator.[^constitution]

### Consequences

* Neutral, because each constitution amendment needs an architecture decision in this
  bundle.[^constitution]

[^constitution]: constitution v3.0.0 Development Workflow and Amendments: decisions in the OKF bundle
[^okf-spec]: OKF SPEC.md v0.3 (commit 527e81a, pinned by the okf skills): bundle format
[^owner-reasons]: Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed
[^adr-log]: Bundle log 2026-12-08: ADR-0001 to ADR-0008 added as proposals
