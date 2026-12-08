---
type: Architecture Section
title: "11. Risks and Technical Debts"
description: "arc42 section 11: identified technical risks and technical debts, ordered by priority."
tags: [arc42, architecture, arc42-section-11]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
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
---

A list of identified technical risks or technical debts, ordered by priority.[^arc42-section-11]

## Content

| # | Risk or debt | Detail |
| --- | --- | --- |
| 1 | Provider terms for subscription credentials | Anthropic states that, unless previously approved, third-party developers may not offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.[^agent-sdk-overview] The constitution limits subscription credentials to the developer's own use in dev.[^constitution] If the framework is offered to other users with subscription credentials: the restriction applies. |
| 2 | Dev environment parity | Twelve-Factor factor X asks for the same type and version of backing services in all environments.[^twelve-factor-x] No source defines the Temporal setup for dev yet. |
| 3 | Unspecified implementation detail | Implementation rules moved out of the constitution are not in force until specs cover them.[^constitution-extract] |

The order is not a priority. No source ranks these items yet.

[^arc42-section-11]: arc42 template (EN), section 11: Risks and Technical Debts
[^agent-sdk-overview]: Claude Agent SDK overview
[^constitution]: Project constitution v3.0.0
[^twelve-factor-x]: The Twelve-Factor App: X. Dev/prod parity
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
