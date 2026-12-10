---
type: Architecture Section
title: "12. Glossary"
description: "arc42 section 12: the most important domain and technical terms that stakeholders use when discussing the system."
tags: [arc42, architecture, arc42-section-12]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: arc42-section-12
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/12_glossary.adoc
    title: "arc42 template (EN), section 12: Glossary"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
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
  - id: spec
    resource: "repository file specs/001-tracer-bullet/spec.md at commit 35623a2 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (Purpose, Key Entities)"
  - id: data-model
    resource: "repository file specs/001-tracer-bullet/data-model.md at commit 35623a2 (outside the bundle)"
    title: "Data model: Tracer Bullet"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md at commit 35623a2 (outside the bundle)"
    title: "Internal contracts: run workflow, ingest API, broker API, sandbox runner"
  - id: evals
    resource: "repository files tools/evals/README.md and tools/evals/RUBRIC.md at commit 35623a2 (outside the bundle)"
    title: "Evals: budget measurements and rubric"
  - id: e2e
    resource: "repository file tools/e2e/mock-model/README.md at commit 35623a2 (outside the bundle)"
    title: "Mock model server"
---

This glossary defines the domain and technical terms that people use about the framework.[^arc42-section-12]
Use these terms, not synonyms.

| Term | Definition |
| --- | --- |
| Budget | A measurable CPU, memory, or latency limit of a component, set from an eval baseline by a rubric. CI fails if a result exceeds it.[^evals] |
| Column-level security (CLS) | Grants per column that limit which columns a role can read or write.[^adr-0017] |
| Component | A deployable framework service, or the sandbox runner. The UI and the CLI are clients, not components.[^constitution-v3-0-1] |
| Constitution Check | The gate in each Spec Kit plan that checks compliance with the constitution.[^constitution-v3-0-1] |
| Credential use record | The audit record of one use of the credential: run ID, time, and result. It never holds the credential.[^spec] |
| Delegated credential | The Claude credential that the user gives to the framework. Agents use it but cannot read it.[^constitution-v3-0-1] |
| dev, test, prod | The three environments of the project.[^constitution-v3-0-1] |
| Durable execution | Execution that survives failures and resumes from its last durable step.[^constitution-v3-0-1] |
| Eval | A measurement of a deployed stack with the mock model. Its result feeds the budgets.[^evals] |
| Final state | `completed`, `stopped`, or `failed`. A final state never changes.[^data-model] |
| Handoff | Control of a conversation moves from one agent to a different agent.[^constitution-extract] |
| Ingest API | The internal API of control-api that receives output chunks and the final state from agent-runtime.[^internal-contracts] |
| Isolation boundary | A container or a microVM in which agent actions run.[^constitution-v3-0-1] |
| Mock model | A test-only mock of the Anthropic Messages API behind credential-broker. It records request headers, so it never runs in prod.[^e2e] |
| Output chunk | One part of the answer of a run, with a sequence number `seq` that starts at 1 and increases per run.[^data-model] |
| Row-level security (RLS) | A PostgreSQL policy that limits the rows a role can read or write; here by `owner_id`.[^adr-0017] |
| Run | One request from a user to the model, executed by the framework. In the tracer bullet: one prompt and one streamed answer.[^spec] |
| Run token | A short-lived token (`rtk_…`) that a sandbox sends to credential-broker instead of the credential. The broker stores only its hash.[^internal-contracts] |
| `RunWorkflow` | The Temporal workflow `agent-runtime.RunWorkflow` that executes one run, with workflow ID `run-<runId>`.[^internal-contracts] |
| Sandbox pod | The Kata pod `run-<runId>` in which the sandbox runner executes one run.[^internal-contracts] |
| Sandbox runner | The TypeScript process in the sandbox pod that calls the model through credential-broker and writes JSON lines to stdout.[^internal-contracts] |
| Subagent | A child agent that a parent agent starts, with a narrower tool set, budget, and context.[^constitution-extract] |
| Temporal | The durable-execution platform of the project.[^temporal] |
| Tracer bullet | The first feature: the thinnest path through every layer of the framework, kept as the skeleton of the product.[^spec] |
| Transfer | One or more agents receive a task and report their results back.[^constitution-extract] |
| Verus | A static verifier for Rust that proves code meets its specification, with no run-time checks.[^verus-guide-overview] |
| Vertical slice | One bounded context that is buildable, testable, and deployable on its own.[^constitution-v3-0-1] |

[^arc42-section-12]: arc42 template (EN), section 12: Glossary
[^constitution-v3-0-1]: Project constitution v3.0.1
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^temporal]: Temporal
[^verus-guide-overview]: Verus guide: overview
[^adr-0017]: ADR-0017: Data ownership, row-level security, and column-level security
[^spec]: Feature specification: Tracer Bullet (Purpose, Key Entities)
[^data-model]: Data model: Tracer Bullet
[^internal-contracts]: Internal contracts: run workflow, ingest API, broker API, sandbox runner
[^evals]: Evals: budget measurements and rubric
[^e2e]: Mock model server
