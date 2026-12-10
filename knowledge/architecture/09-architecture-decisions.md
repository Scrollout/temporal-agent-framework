---
type: Architecture Section
title: "9. Architecture Decisions"
description: "arc42 section 9: important, expensive, large-scale, or risky architecture decisions with their rationales."
tags: [arc42, architecture, arc42-section-09]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T19:44:07Z" }
sources:
  - id: arc42-section-9
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/09_architecture_decisions.adoc
    title: "arc42 template (EN), section 9: Architecture Decisions"
  - id: adr-status
    resource: /architecture/decisions/index.md
    title: "Architecture decisions (status in the frontmatter of each ADR)"
---

This section lists the important, expensive, or risky architecture decisions of the framework.[^arc42-section-9]
Each decision is one ADR concept in [decisions](decisions/index.md), with its context, options, and consequences.
The [Solution Strategy](04-solution-strategy.md) summarizes the most important ones; this list does not repeat them.

## Decision Log

The list is in the order of the decisions. Status `draft` means the project owner has not approved the ADR yet.[^adr-status]

| Decision | Summary | Status |
| --- | --- | --- |
| [ADR-0001](decisions/adr-0001-temporal-durable-execution.md) | Temporal for durable execution. | draft |
| [ADR-0002](decisions/adr-0002-credentials-per-environment.md) | Claude credential source per environment. | draft |
| [ADR-0003](decisions/adr-0003-zero-knowledge-credential-delegation.md) | Agents never have access to the credential. | draft |
| [ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md) | Container and microVM isolation, including Kata Containers. | draft |
| [ADR-0005](decisions/adr-0005-twelve-factor-configuration.md) | Twelve-Factor App and externalized configuration. | draft |
| [ADR-0006](decisions/adr-0006-modular-vertical-slices.md) | Modular vertical slices. | draft |
| [ADR-0007](decisions/adr-0007-spec-driven-development.md) | Spec-driven development with GitHub Spec Kit. | draft |
| [ADR-0008](decisions/adr-0008-okf-arc42-documentation.md) | Architecture documentation in OKF with the arc42 structure. | draft |
| [ADR-0009](decisions/adr-0009-repository-layout-and-naming.md) | Repository layout and naming. | accepted |
| [ADR-0010](decisions/adr-0010-local-temporal-in-containers.md) | Local full Temporal per developer in containers. | draft |
| [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md) | PostgreSQL backing services and pinned versions for Temporal. | draft |
| [ADR-0012](decisions/adr-0012-k3s-hosting-and-environment-mapping.md) | k3s hosting and environment mapping. Dev part superseded by ADR-0019. | draft |
| [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md) | Telemetry export and OpenTelemetry Collector. | draft |
| [ADR-0014](decisions/adr-0014-prompt-delivery-as-env-var.md) | Prompt delivery to the sandbox as an environment variable. | draft |
| [ADR-0015](decisions/adr-0015-runner-backends-per-environment.md) | Sandbox runner with two model backends. | draft |
| [ADR-0016](decisions/adr-0016-verus-formal-verification.md) | Verus for formal verification of security-critical Rust logic. | draft |
| [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md) | Data ownership, row-level security, and column-level security. | draft |
| [ADR-0018](decisions/adr-0018-components-and-telemetry-scope.md) | Components and the scope of telemetry. | accepted |
| [ADR-0019](decisions/adr-0019-dev-on-k3s-apps-via-argocd.md) | dev on k3s-apps through ArgoCD; test and prod undeployed. | draft |

[^arc42-section-9]: arc42 template (EN), section 9: Architecture Decisions
[^adr-status]: Architecture decisions (status in the frontmatter of each ADR)
