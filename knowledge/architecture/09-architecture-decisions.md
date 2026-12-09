---
type: Architecture Section
title: "9. Architecture Decisions"
description: "arc42 section 9: important, expensive, large-scale, or risky architecture decisions with their rationales."
tags: [arc42, architecture, arc42-section-09]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T09:15:00Z" }
sources:
  - id: arc42-section-9
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/09_architecture_decisions.adoc
    title: "arc42 template (EN), section 9: Architecture Decisions"
---

Important, expensive, large-scale, or risky architecture decisions, including their rationales. A decision means selecting one alternative based on given criteria. Avoid redundancy: a decision can instead be documented locally, for example in the white box of one building block.[^arc42-section-9]

## Content

| Decision | Summary |
| --- | --- |
| [ADR-0001](decisions/adr-0001-temporal-durable-execution.md) | Temporal for durable execution. |
| [ADR-0002](decisions/adr-0002-credentials-per-environment.md) | Claude credential source per environment. |
| [ADR-0003](decisions/adr-0003-zero-knowledge-credential-delegation.md) | Agents never have access to the credential. |
| [ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md) | Container and microVM isolation, including Kata Containers. |
| [ADR-0005](decisions/adr-0005-twelve-factor-configuration.md) | Twelve-Factor App and externalized configuration. |
| [ADR-0006](decisions/adr-0006-modular-vertical-slices.md) | Modular vertical slices. |
| [ADR-0007](decisions/adr-0007-spec-driven-development.md) | Spec-driven development with GitHub Spec Kit. |
| [ADR-0008](decisions/adr-0008-okf-arc42-documentation.md) | Architecture documentation in OKF with the arc42 structure. |
| [ADR-0009](decisions/adr-0009-repository-layout-and-naming.md) | Repository layout and naming. |
| [ADR-0010](decisions/adr-0010-local-temporal-in-containers.md) | Local full Temporal per developer in containers. |
| [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md) | PostgreSQL backing services and pinned versions for Temporal. |
| [ADR-0012](decisions/adr-0012-k3s-hosting-and-environment-mapping.md) | k3s hosting and environment mapping. |
| [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md) | Telemetry export and OpenTelemetry Collector. |
| [ADR-0014](decisions/adr-0014-prompt-delivery-as-env-var.md) | Prompt delivery to the sandbox as an environment variable. |
| [ADR-0015](decisions/adr-0015-runner-backends-per-environment.md) | Sandbox runner with two model backends. |
| [ADR-0016](decisions/adr-0016-verus-formal-verification.md) | Verus for formal verification of security-critical Rust logic. |
| [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md) | Data ownership, row-level security, and column-level security. |
| [ADR-0018](decisions/adr-0018-components-and-telemetry-scope.md) | Components and the scope of telemetry. |

[^arc42-section-9]: arc42 template (EN), section 9: Architecture Decisions
