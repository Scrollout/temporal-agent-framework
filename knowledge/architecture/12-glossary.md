---
type: Architecture Section
title: "12. Glossary"
description: "arc42 section 12: the most important domain and technical terms that stakeholders use when discussing the system."
tags: [arc42, architecture, arc42-section-12]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T20:45:00Z" }
sources:
  - id: arc42-section-12
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/12_glossary.adoc
    title: "arc42 template (EN), section 12: Glossary"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
  - id: temporal
    resource: "https://temporal.io/"
    title: "Temporal"
  - id: verus-guide-overview
    resource: https://verus-lang.github.io/verus/guide/
    title: "Verus guide: overview"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: Data ownership, row-level security, and column-level security"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
---

The most important domain and technical terms that stakeholders use when discussing the system. The glossary can also serve as the source for translations in multi-language teams.[^arc42-section-12]

## Content

| Term | Definition |
| --- | --- |
| Delegated credential | The Claude credential that the user gives to the framework. Agents use it but cannot read it.[^constitution] |
| Handoff | Control of a conversation moves from one agent to a different agent.[^constitution-extract] |
| Transfer | One or more agents receive a task and report their results back.[^constitution-extract] |
| Subagent | A child agent that a parent agent starts, with a narrower tool set, budget, and context.[^constitution-extract] |
| Durable execution | Execution that survives failures and resumes from its last durable step.[^constitution] |
| Component | A deployable framework service, or the sandbox runner. The UI and the CLI are clients, not components.[^constitution-v3-0-1] |
| Temporal | The durable-execution platform of the project.[^temporal] |
| Verus | A static verifier for Rust that proves code meets its specification, with no run-time checks.[^verus-guide-overview] |
| Row-level security (RLS) | A PostgreSQL policy that limits the rows a role can read or write; here by `owner_id`.[^adr-0017] |
| Column-level security (CLS) | Grants per column that limit which columns a role can read or write.[^adr-0017] |
| Isolation boundary | A container or a microVM in which agent actions run.[^constitution] |
| Vertical slice | One bounded context that is buildable, testable, and deployable on its own.[^constitution] |
| dev, test, prod | The three environments of the project.[^constitution] |
| Constitution Check | The gate in each Spec Kit plan that checks compliance with the constitution.[^constitution] |

[^arc42-section-12]: arc42 template (EN), section 12: Glossary
[^constitution]: Project constitution v3.0.0
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^temporal]: Temporal
[^verus-guide-overview]: Verus guide: overview
[^adr-0017]: ADR-0017: Data ownership, row-level security, and column-level security
[^constitution-v3-0-1]: Project constitution v3.0.1
