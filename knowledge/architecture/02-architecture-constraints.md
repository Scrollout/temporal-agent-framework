---
type: Architecture Section
title: "2. Architecture Constraints"
description: "arc42 section 2: requirements that constrain the freedom of design, implementation, and development-process decisions."
tags: [arc42, architecture, arc42-section-02]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: arc42-section-2
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/02_architecture_constraints.adoc
    title: "arc42 template (EN), section 2: Architecture Constraints"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
---

Any requirement that constrains software architects in their freedom of design and implementation decisions, or decisions about the development process. Such constraints sometimes go beyond individual systems and are valid for whole organizations and companies.[^arc42-section-2]

## Technical Constraints

| Constraint | Detail |
| --- | --- |
| Durable-execution platform | Temporal (temporal.io). |
| Model provider | Claude (Anthropic). |
| Isolation runtimes | Containers, and microVMs including Kata Containers. |
| Configuration | Each deployable service satisfies all twelve factors of the Twelve-Factor App. |

All rows come from the constitution.[^constitution]

## Environment Constraints

There are exactly three environments: dev, test, and prod.[^constitution]

| Environment | Claude credential |
| --- | --- |
| dev | The developer's own Claude subscription, for the developer's own use only. |
| test | Anthropic API key for test. |
| prod | Anthropic API key for prod. |

Credentials, execution history, and data do not cross environments. Changes flow
dev → test → prod, and prod runs only artifacts that passed test.[^constitution]
The owner set the credential split.[^owner-requirements]

## Organizational Constraints

* Each feature follows the Spec Kit workflow, and each plan passes the Constitution Check.
* Architecture decisions are recorded in this bundle with the OKF skills.
* The product keeps its own branding and does not present itself as Claude Code or as an
  Anthropic product.

All items come from the constitution.[^constitution]

[^arc42-section-2]: arc42 template (EN), section 2: Architecture Constraints
[^constitution]: Project constitution v3.0.0
[^owner-requirements]: Owner requirements (session notes)
