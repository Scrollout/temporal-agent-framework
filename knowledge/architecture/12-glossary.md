---
type: Architecture Section
title: "12. Glossary"
description: "arc42 section 12: the most important domain and technical terms that stakeholders use when discussing the system."
tags: [arc42, architecture, arc42-section-12]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T19:25:43Z" }
sources:
  - id: constitution-v3-0-1
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md"
    title: "constitution v3.0.1: principles I, II, IV, IX; three environments; Constitution Check; component"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: constitution-extract
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/specs/_backlog/constitution-extract.md?plain=1#L64-L74"
    title: "constitution draft v2.1.0 extract III (not in force): handoff, transfer, subagent"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: RLS on owner_id and column-level grants (CLS)"
  - id: spec
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/spec.md"
    title: "spec.md Purpose and Key Entities: tracer bullet, run, credential use record"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: data-model
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/data-model.md?plain=1#L5-L42"
    title: "data-model.md Run and OutputChunk: final states never change; seq starts at 1"
    last_modified: "2026-12-09T01:10:15+02:00"
  - id: internal-contracts
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/contracts/internal-contracts.md"
    title: "internal-contracts.md sections 1-4: RunWorkflow, ingest API, rtk_ run tokens, sandbox runner"
    last_modified: "2026-12-10T03:00:23+02:00"
  - id: evals
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/tools/evals"
    title: "tools/evals README.md and RUBRIC.md: evals with the mock model set budgets; CI fails above"
    last_modified: "2026-12-10T10:17:14+02:00"
  - id: e2e
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/tools/e2e/mock-model/README.md?plain=1#L3-L5"
    title: "mock-model README: test-only Messages API mock; records headers; never in prod"
    last_modified: "2026-12-09T12:57:50+02:00"
---

This glossary defines the domain and technical terms that people use about the framework.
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
| Invariant probe | A read-only SQL function of a service that counts the violations of each formal property in its database; it returns counts only ([ADR-0021](decisions/adr-0021-formal-verification.md)). |
| Isolation boundary | A container or a microVM in which agent actions run.[^constitution-v3-0-1] |
| Kani | A bounded model checker for Rust; it proves a property of a function for all inputs up to a stated size ([ADR-0021](decisions/adr-0021-formal-verification.md)). |
| Mock model | A test-only mock of the Anthropic Messages API behind credential-broker. It records request headers, so it never runs in prod.[^e2e] |
| Output chunk | One part of the answer of a run, with a sequence number `seq` that starts at 1 and increases per run.[^data-model] |
| Quint | A typed specification language with TLA semantics; the project writes its protocol models in it and checks them with TLC ([ADR-0021](decisions/adr-0021-formal-verification.md)). |
| Row-level security (RLS) | A PostgreSQL policy that limits the rows a role can read or write; here by `owner_id`.[^adr-0017] |
| Run | One request from a user to the model, executed by the framework. In the tracer bullet: one prompt and one streamed answer.[^spec] |
| Run token | A short-lived token (`rtk_…`) that a sandbox sends to credential-broker instead of the credential. The broker stores only its hash.[^internal-contracts] |
| `RunWorkflow` | The Temporal workflow `agent-runtime.RunWorkflow` that executes one run, with workflow ID `run-<runId>`.[^internal-contracts] |
| Sandbox pod | The Kata pod `run-<runId>` in which the sandbox runner executes one run.[^internal-contracts] |
| Sandbox runner | The TypeScript process in the sandbox pod that calls the model through credential-broker and writes JSON lines to stdout.[^internal-contracts] |
| Seeded defect | A deliberate bug in a model, a harness, or a test variant that the check of its property must find; also called a mutant ([ADR-0021](decisions/adr-0021-formal-verification.md)). |
| Subagent | A child agent that a parent agent starts, with a narrower tool set, budget, and context.[^constitution-extract] |
| Temporal | The durable-execution platform of the project ([ADR-0001](decisions/adr-0001-temporal-durable-execution.md)). |
| Tracer bullet | The first feature: the thinnest path through every layer of the framework, kept as the skeleton of the product.[^spec] |
| Transfer | One or more agents receive a task and report their results back.[^constitution-extract] |
| Verus | A static verifier for Rust that proves code meets its specification, with no run-time checks. Proposed in [ADR-0016](decisions/adr-0016-verus-formal-verification.md), superseded by Kani in [ADR-0021](decisions/adr-0021-formal-verification.md). |
| Vertical slice | One bounded context that is buildable, testable, and deployable on its own.[^constitution-v3-0-1] |

[^constitution-v3-0-1]: constitution v3.0.1: principles I, II, IV, IX; three environments; Constitution Check; component
[^constitution-extract]: constitution draft v2.1.0 extract III (not in force): handoff, transfer, subagent
[^adr-0017]: ADR-0017: RLS on owner_id and column-level grants (CLS)
[^spec]: spec.md Purpose and Key Entities: tracer bullet, run, credential use record
[^data-model]: data-model.md Run and OutputChunk: final states never change; seq starts at 1
[^internal-contracts]: internal-contracts.md sections 1-4: RunWorkflow, ingest API, rtk_ run tokens, sandbox runner
[^evals]: tools/evals README.md and RUBRIC.md: evals with the mock model set budgets; CI fails above
[^e2e]: mock-model README: test-only Messages API mock; records headers; never in prod
