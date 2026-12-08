---
type: Architecture Decision
title: "ADR-0008: Architecture documentation in OKF with arc42"
description: "Architecture documentation is an OKF bundle structured by the arc42 template."
tags: [adr, documentation, okf, arc42]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: okf-spec
    resource: "https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md"
    title: "Open Knowledge Format v0.3 specification"
  - id: arc42
    resource: "https://arc42.org"
    title: "arc42"
---

Architecture documentation is an OKF bundle structured by the arc42 template.

## Context

Architecture decisions that affect a principle, a constraint, or a contract must be recorded.
[^constitution]

## Decision

Architecture documentation is an Open Knowledge Format bundle in `knowledge/`.[^okf-spec] It
follows the arc42 structure.[^arc42] The `okf-generate` skill writes it, the `okf-consume` skill
reads it, and the bundle passes the OKF validator.[^constitution]

## Consequences

* Each constitution amendment needs an architecture decision in this bundle.[^constitution]

[^constitution]: Project constitution v3.0.0
[^okf-spec]: Open Knowledge Format v0.3 specification
[^arc42]: arc42
