---
type: Architecture Section
title: "11. Risks and Technical Debts"
description: "arc42 section 11: identified technical risks and technical debts, ordered by priority."
tags: [arc42, architecture, arc42-section-11]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T22:30:00Z" }
sources:
  - id: arc42-section-11
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/11_technical_risks.adoc
    title: "arc42 template (EN), section 11: Risks and Technical Debts"
  - id: agent-sdk-overview
    resource: "https://code.claude.com/docs/en/agent-sdk/overview"
    title: "Claude Agent SDK overview"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: twelve-factor-x
    resource: "https://12factor.net/dev-prod-parity"
    title: "The Twelve-Factor App: X. Dev/prod parity"
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: temporal-persistence
    resource: "https://docs.temporal.io/temporal-service/persistence"
    title: "Temporal docs: Persistence"
    last_modified: "2026-12-02"
---

A list of identified technical risks or technical debts, ordered by priority.[^arc42-section-11]

## Content

| Priority | Risk or debt | Detail |
| --- | --- | --- |
| 1 | Provider terms for subscription credentials | Anthropic states that, unless previously approved, third-party developers may not offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.[^agent-sdk-overview] The constitution limits subscription credentials to the developer's own use in dev.[^constitution] If the framework is offered to other users with subscription credentials: the restriction applies. The credential broker stores and forwards the dev token; the project owner accepts this risk for dev only (ADR-0002).[^owner-decisions] |
| 2 | Dev environment parity | Twelve-Factor factor X asks for the same type and version of backing services in all environments.[^twelve-factor-x] Mitigated by [ADR-0010](decisions/adr-0010-local-temporal-in-containers.md): each developer runs a full Temporal service in containers.[^owner-decisions] [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md) sets PostgreSQL and exact version pins in one configuration file for all environments.[^owner-decisions] Pins: Temporal Server v1.32.3, PostgreSQL 16.6. Open: the configuration file that holds the pins does not exist yet. |
| 3 | Unspecified implementation detail | Implementation rules moved out of the constitution are not in force until specs cover them.[^constitution-extract] |
| 4 | Visibility volume in prod | Temporal recommends Elasticsearch or OpenSearch as the visibility store for high-volume production.[^temporal-persistence] Mitigated by the planned fallback in [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md): OpenSearch, triggered by the budget evals.[^owner-decisions] |

The project owner set the priority: 1 is the highest.[^owner-decisions]

[^arc42-section-11]: arc42 template (EN), section 11: Risks and Technical Debts
[^agent-sdk-overview]: Claude Agent SDK overview
[^constitution]: Project constitution v3.0.0
[^twelve-factor-x]: The Twelve-Factor App: X. Dev/prod parity
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^owner-decisions]: Owner decisions (session notes)
[^temporal-persistence]: Temporal docs: Persistence
