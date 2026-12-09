---
type: Architecture Section
title: "8. Cross-cutting Concepts"
description: "arc42 section 8: practices, patterns, regulations, and solution ideas that apply across multiple building blocks."
tags: [arc42, architecture, arc42-section-08]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T20:45:00Z" }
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
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
  - id: adr-0016
    resource: /architecture/decisions/adr-0016-verus-formal-verification.md
    title: "ADR-0016: Verus for formal verification of security-critical Rust logic"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: Data ownership, row-level security, and column-level security"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: adr-0018
    resource: /architecture/decisions/adr-0018-components-and-telemetry-scope.md
    title: "ADR-0018: Components and the scope of telemetry"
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

## Data Ownership and Access Control

* Each service owns its own database; no service has a role in another service's
  database.[^adr-0017]
* A migrator role owns the schema; the service uses a least-privilege runtime role that cannot
  bypass RLS.[^adr-0017]
* Row-level security on `owner_id` scopes runs and output per owner. Without `app.owner_id`, a
  session sees no rows.[^adr-0017]
* Column-level grants limit updates, make output and audit append-only, and hide token
  hashes.[^adr-0017]

Detail: [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md).

## Configuration

Secrets, environment-specific values, names, data, and queries are not hardcoded. Code does not
branch on an environment name. One build artifact runs in each environment.[^constitution]

## Observability

Each component emits structured logs, metrics, and traces, correlated across agents. Telemetry
contains no secrets.[^constitution] A component is a deployable framework service or the sandbox
runner; the UI and the CLI are not components.[^constitution-v3-0-1] The sandbox runner exports no
telemetry itself: agent-runtime emits its events as logs, metrics, and spans of the run.[^adr-0018]

* The shared library `libs/telemetry` exports all three signals over OTLP/HTTP and redacts them
  before export.[^adr-0013]
* One OpenTelemetry Collector in namespace `platform` receives them and prints them with a debug
  exporter. There is no telemetry backend and no retention yet.[^adr-0013]
* Metric attributes are bounded and hold no run ID; traces and logs carry the correlation to the
  run.[^adr-0013]

Detail: [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md).

## Testing

Tests are written before the implementation and fail first. Tests do not depend on live model
calls by default.[^constitution]

## Formal Verification

* Pure, synchronous Rust functions on a security boundary are verified with Verus, e.g. run-token
  format, `run_id` validation, and log redaction.[^adr-0016]
* Async, I/O, and framework code is not verified; tests cover it.[^adr-0016]
* CI runs `cargo verus verify` with `--no-cheating` on opted-in crates at a pinned Verus
  release.[^adr-0016]

Detail: [ADR-0016](decisions/adr-0016-verus-formal-verification.md).

## Open Detail

Implementation detail for these concepts (e.g. credential broker, payload encryption, sandbox
hardening) is in the extracted draft. It is not in force and waits for specs.[^constitution-extract]

[^arc42-section-8]: arc42 template (EN), section 8: Cross-cutting Concepts
[^constitution]: Project constitution v3.0.0
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^adr-0013]: ADR-0013: Telemetry export and OpenTelemetry Collector
[^adr-0016]: ADR-0016: Verus for formal verification of security-critical Rust logic
[^adr-0017]: ADR-0017: Data ownership, row-level security, and column-level security
[^constitution-v3-0-1]: Project constitution v3.0.1
[^adr-0018]: ADR-0018: Components and the scope of telemetry
