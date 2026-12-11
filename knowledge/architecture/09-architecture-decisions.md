---
type: Architecture Section
title: "9. Architecture Decisions"
description: "arc42 section 9: important, expensive, large-scale, or risky architecture decisions with their rationales."
tags: [arc42, architecture, arc42-section-09]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T22:14:30Z" }
sources:
  - id: adr-status
    resource: /architecture/decisions/index.md
    title: "Decisions index: the ADRs, each with its OKF status in frontmatter"
  - id: arc42-docs-section-9
    resource: https://docs.arc42.org/section-9/
    title: "arc42 docs section 9: ADR structures listed at adr.github.io"
  - id: arc42-tip-9-5
    resource: https://docs.arc42.org/tips/9-5/
    title: "arc42 Tip 9-5: ADR titles are short noun phrases, e.g. ADR 1: ..."
    last_modified: "2016-03-01"
  - id: madr-template
    resource: https://github.com/adr/madr/blob/2475fe1973f66a12aaf58a91d8fa7b42c0f5ea3d/template/adr-template.md
    title: "MADR 4.0.0 adr-template.md: elements, optional YAML keys, status values"
    last_modified: "2024-09-17T10:59:52Z"
  - id: madr-docs
    resource: https://adr.github.io/madr/
    title: "MADR docs: 4.0.0 is the latest release"
  - id: madr-adr-0002
    resource: https://github.com/adr/madr/blob/2475fe1973f66a12aaf58a91d8fa7b42c0f5ea3d/docs/decisions/0002-do-not-use-numbers-in-headings.md
    title: "MADR ADR-0002: heading holds the title only, no number"
    last_modified: "2022-06-06T12:42:29Z"
  - id: okf-frontmatter
    resource: "https://github.com/open-knowledge-format/open-knowledge-format/blob/527e81aff55992be21507e97004286789126f88c/SPEC.md#54-lifecycle-status-and-superseded_by"
    title: "OKF v0.3 SPEC.md 5.4: status is draft, stable, or deprecated"
    last_modified: "2026-11-18T17:00:25Z"
  - id: adr-log
    resource: /log.md
    title: "Bundle log: proposal and approval dates of each ADR"
---

This section lists the important, expensive, or risky architecture decisions of the framework.
Each decision is one Architecture Decision Record (ADR) concept in [decisions](decisions/index.md).
The [Solution Strategy](04-solution-strategy.md) summarizes the most important ones; this list does not repeat them.

## ADR Format

Each ADR follows MADR 4.0.0 (Markdown Architectural Decision Records), the latest MADR release.[^madr-docs]
The arc42 documentation points to adr.github.io for ADR structures.[^arc42-docs-section-9]
MADR is one of them. The table maps the elements of the MADR template to the ADR file.[^madr-template]

| MADR element | Place in the ADR | Required | Content |
| --- | --- | --- | --- |
| Title | frontmatter `title`, and the `#` heading | yes | Frontmatter: `ADR-NNNN:` and a short noun phrase.[^arc42-tip-9-5] Heading: the title only, without the number.[^madr-adr-0002] |
| Context and Problem Statement | `## Context and Problem Statement` | yes | The forces and the problem.[^madr-template] |
| Decision Drivers | `## Decision Drivers` | no | Forces and concerns, as a list.[^madr-template] |
| Considered Options | `## Considered Options` | yes | The title of each option.[^madr-template] The chosen option is first. |
| Decision Outcome | `## Decision Outcome` | yes | `Chosen option: "<title>", because <justification>.`, then the details of the decision.[^madr-template] |
| Consequences | `### Consequences` | no | `Good, because …`, `Neutral, because …`, or `Bad, because …`.[^madr-template] |
| Confirmation | `### Confirmation` | no | How compliance with the decision is checked, e.g. a test or a CI check.[^madr-template] |
| Pros and Cons of the Options | `## Pros and Cons of the Options` | no | One `###` per option: a description, or `Good`, `Neutral`, and `Bad` arguments.[^madr-template] |
| Status, date, decision-makers | One line under the summary paragraph | yes | `**Status:** … · **Date:** … · **Decision-makers:** project owner`.[^madr-template] |
| More Information | `## More Information` | no | Links to other ADRs, supersessions, amendments, when to revisit, open questions.[^madr-template] |

* The body starts with the `#` heading, the summary paragraph of the OKF concept, and the status line. MADR elements follow.
* MADR places `status`, `date`, `decision-makers`, `consulted`, and `informed` in YAML frontmatter.
  All five are optional.[^madr-template]
* The ADRs omit these five keys. OKF defines `status` as the concept lifecycle: `draft`, `stable`, or `deprecated`.[^okf-frontmatter]
* The status line under the summary gives the ADR status, its date, and the decision-makers. Status values: `proposed`, `rejected`, `accepted`, `deprecated`, `superseded by ADR-NNNN`, or `superseded in part by ADR-NNNN`.[^madr-template]
* Decision-makers name a role, not a person. `consulted` and `informed` are not recorded.
* A change to a decided ADR is an amendment in More Information, with its date. The original text stays.
* OKF `status: draft` means the project owner has not approved the ADR yet.[^adr-status] Its ADR status is `proposed`.
* Rejected alternatives are in Considered Options and in Pros and Cons of the Options.
* Extra subsections, e.g. `### When to revisit` or `### Open questions`, are in More Information.

## Decision Log

The list is in the order of the decisions. The dates come from the bundle log.[^adr-log]

| Decision | Summary | Status |
| --- | --- | --- |
| [ADR-0001](decisions/adr-0001-temporal-durable-execution.md) | Temporal for durable execution. | proposed 2026-12-08 |
| [ADR-0002](decisions/adr-0002-credentials-per-environment.md) | Claude credential source per environment. | proposed 2026-12-08 |
| [ADR-0003](decisions/adr-0003-zero-knowledge-credential-delegation.md) | Agents never have access to the credential. | proposed 2026-12-08 |
| [ADR-0004](decisions/adr-0004-container-and-microvm-isolation.md) | Container and microVM isolation, including Kata Containers. | proposed 2026-12-08 |
| [ADR-0005](decisions/adr-0005-twelve-factor-configuration.md) | Twelve-Factor App and externalized configuration. | proposed 2026-12-08 |
| [ADR-0006](decisions/adr-0006-modular-vertical-slices.md) | Modular vertical slices. | proposed 2026-12-08 |
| [ADR-0007](decisions/adr-0007-spec-driven-development.md) | Spec-driven development with GitHub Spec Kit. | proposed 2026-12-08 |
| [ADR-0008](decisions/adr-0008-okf-arc42-documentation.md) | Architecture documentation in OKF with the arc42 structure. | proposed 2026-12-08 |
| [ADR-0009](decisions/adr-0009-repository-layout-and-naming.md) | Repository layout and naming. | accepted 2026-12-08 (proposed 2026-12-08) |
| [ADR-0010](decisions/adr-0010-local-temporal-in-containers.md) | Local full Temporal per developer in containers. | accepted 2026-12-11 (proposed 2026-12-08); place of dev superseded 2026-12-10 by ADR-0019 |
| [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md) | PostgreSQL backing services and pinned versions for Temporal. | accepted 2026-12-11 (proposed 2026-12-08) |
| [ADR-0012](decisions/adr-0012-k3s-hosting-and-environment-mapping.md) | k3s hosting and environment mapping. | accepted 2026-12-11 (proposed 2026-12-08); dev part superseded 2026-12-10 by ADR-0019 |
| [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md) | Telemetry export and OpenTelemetry Collector. | accepted 2026-12-11 (proposed 2026-12-09) |
| [ADR-0014](decisions/adr-0014-prompt-delivery-as-env-var.md) | Prompt delivery to the sandbox as an environment variable. | accepted 2026-12-11 (proposed 2026-12-09) |
| [ADR-0015](decisions/adr-0015-runner-backends-per-environment.md) | Sandbox runner with two model backends. | accepted 2026-12-11 (proposed 2026-12-09) |
| [ADR-0016](decisions/adr-0016-verus-formal-verification.md) | Verus for formal verification of security-critical Rust logic. | proposed 2026-12-09; superseded 2026-12-11 by ADR-0021 |
| [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md) | Data ownership, row-level security, and column-level security. | proposed 2026-12-09 |
| [ADR-0018](decisions/adr-0018-components-and-telemetry-scope.md) | Components and the scope of telemetry. | accepted 2026-12-10 (proposed 2026-12-09) |
| [ADR-0019](decisions/adr-0019-dev-on-k3s-apps-via-argocd.md) | dev on k3s-apps through ArgoCD; test and prod undeployed. | proposed 2026-12-10 |
| [ADR-0020](decisions/adr-0020-osv-scanner-vulnerability-checks.md) | OSV-Scanner for vulnerability checks in CI. | accepted 2026-12-11 (proposed 2026-12-11) |
| [ADR-0021](decisions/adr-0021-formal-verification.md) | Formal verification with Quint models, model-based conformance, Kani proofs, and environment levels. | accepted 2026-12-11 (proposed 2026-12-11) |

[^adr-status]: Decisions index: the ADRs, each with its OKF status in frontmatter
[^arc42-docs-section-9]: arc42 docs section 9: ADR structures listed at adr.github.io
[^arc42-tip-9-5]: arc42 Tip 9-5: ADR titles are short noun phrases, e.g. ADR 1: ...
[^madr-template]: MADR 4.0.0 adr-template.md: elements, optional YAML keys, status values
[^madr-docs]: MADR docs: 4.0.0 is the latest release
[^madr-adr-0002]: MADR ADR-0002: heading holds the title only, no number
[^okf-frontmatter]: OKF v0.3 SPEC.md 5.4: status is draft, stable, or deprecated
[^adr-log]: Bundle log: proposal and approval dates of each ADR
