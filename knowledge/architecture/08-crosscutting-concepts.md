---
type: Architecture Section
title: "8. Cross-cutting Concepts"
description: "arc42 section 8: practices, patterns, regulations, and solution ideas that apply across multiple building blocks."
tags: [arc42, architecture, arc42-section-08]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: arc42-section-8
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/08_concepts.adoc
    title: "arc42 template (EN), section 8: Cross-cutting Concepts"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
---

This section describes crosscutting concepts: practices, patterns, regulations, or solution ideas. Such concepts are often related to multiple building blocks.[^arc42-section-8]

## Credential Handling

Agents, their tools, and their sandboxes cannot read the credential in any form. The credential
does not appear in prompts, tool results, logs, traces, or execution history. Each use is scoped,
limited, revocable, and audited.[^constitution]

## Durability and Retries

Each step with side effects is safe to retry (idempotent). A change to execution logic does not
break running executions.[^constitution]

## Least Privilege

Each agent receives only the tools and permissions that its task needs. Delegation never widens
permissions. Sandboxes deny network access, privileges, and resources by default.[^constitution]

## Configuration

Secrets, environment-specific values, names, data, and queries are not hardcoded. Code does not
branch on an environment name. One build artifact runs in each environment.[^constitution]

## Observability

Each component emits structured logs, metrics, and traces, correlated across agents. Telemetry
contains no secrets.[^constitution]

## Testing

Tests are written before the implementation and fail first. Tests do not depend on live model
calls by default.[^constitution]

## Open Detail

Implementation detail for these concepts (e.g. credential broker, payload encryption, sandbox
hardening) is in the extracted draft. It is not in force and waits for specs.[^constitution-extract]

[^arc42-section-8]: arc42 template (EN), section 8: Cross-cutting Concepts
[^constitution]: Project constitution v3.0.0
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
