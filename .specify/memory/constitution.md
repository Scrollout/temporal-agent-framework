<!--
Sync Impact Report (amendment 3.1.0; approved)

- Status: APPROVED. In force since 2026-12-11: the maintainer approved it by the merge of PR #2
  (Governance, Amendments). The project owner asked for this amendment on 2026-12-11 (spec 002, FR-020; research.md R9).
- Version change: 3.0.1 → 3.1.0.
- Bump rationale: MINOR. Principle VII gets a new rule (formal checks); guidance is materially expanded.
  No principle or governance rule is removed or redefined.
- Modified principles: VII. Test-First and Observable (title unchanged; one rule and its definition added).
- Added sections: none. Removed sections: none.
- Architecture decision: ADR-0021 (knowledge/architecture/decisions/adr-0021-formal-verification.md),
  status accepted. It supersedes ADR-0016.
- Templates and guidance:
  - .specify/templates/spec-template.md: DONE. Section "Formal properties" (task T067).
  - .specify/templates/plan-template.md: NO CHANGE. Its Constitution Check gates come from this file.
  - .specify/templates/tasks-template.md: NO CHANGE. Seeded defects are tasks of the features that add properties.
  - AGENTS.md: DONE. The verify commands and tools (task T068).
- Migration plan (affected code and documentation):
  1. Spec 001 (tracer bullet) lists protocol properties of the run lifecycle, the run token, and the audit.
     Spec 002 takes them over: tools/verification/properties.yaml is the coverage list.
     - Run lifecycle (spec 001 data-model.md state transitions; FR-004, FR-005, FR-006, FR-007b):
       P-RUN-01, P-RUN-02, P-RUN-03, P-LIMIT-01, P-CHUNK-01, P-CHUNK-02.
     - Run token and audit (spec 001 data-model.md RunToken, CredentialUseRecord):
       P-TOKEN-01, P-TOKEN-02, P-AUDIT-01, P-AUDIT-02, P-AUDIT-03.
     - Workflow and reconciler (spec 001 FR-005, FR-010, FR-011, FR-012; Principle II): P-WF-01, P-WF-02, P-WF-03, P-REC-01.
     - Credential functions (spec 001 FR-016, run-token format; Principle I): P-FN-01, P-FN-02, P-FN-03;
       P-FN-04 (no panic, overflow, or out-of-bounds read) comes from spec 002 User Story 3.
  2. State on 2026-12-12: 21 properties in tools/verification/properties.yaml.
     13 proved by Quint models (protocol properties at 1 run; the run limit and a random search at the
     pull request bounds; spec 002 FR-012a, amended 2026-12-12).
     4 bounded: P-FN-01 to P-FN-04, checked by Kani proofs and bounded exhaustive tests.
     2 conformance_checked: P-TOKEN-02 and P-AUDIT-03 (their rules are SQL; a conformance check links the
     model to them). P-AUDIT-03 since spec 002 T095 (the audit sweeper).
     2 not_covered: P-CRED-01, P-CRED-02.
     Each covered property has a seeded defect that makes its check fail.
     Built in spec 002: the conformance checks of the run store, the run tokens, and RunWorkflow
     (User Story 2), the history checker, the runtime checks (run in dev; test is undeployed), the weekly run,
     and the prod gate.
  3. Open gaps, owned by spec 002 or a later feature:
     - CLOSED 2026-12-12 (spec 002, T095): P-AUDIT-03. The credential-broker audit sweeper ends old pending
       records; a model check with seeded defects and the conformance check cover it (status conformance_checked).
       Owner decision 2026-12-12, "add a sweeper"; it replaces the runtime-monitor decision (spec 002 plan.md,
       Complexity Tracking).
     - The credential information flow of spec 001 (Principle I: an agent cannot read the credential)
       has no formal model yet. Spec 002 User Story 4 is deferred to a later feature (FR-008).
       Until then, the credential probe test stays the evidence; the coverage list shows P-CRED-* as not covered.
  4. Each new spec states its properties and which need a formal check (spec template, T067).
     A plan that changes a modelled protocol updates the model first (spec 002 FR-019).
  5. Existing features with an open gap record it in Complexity Tracking of their plan until it is closed.
- Follow-up TODOs: none open for this amendment.
-->
# Temporal Agent Framework Constitution

## Core Principles

### I. Zero-Knowledge Credential Delegation (NON-NEGOTIABLE)

The user delegates a Claude credential to the framework.
Agents use the credential. Agents never have access to it.

- Agents, their tools, and their sandboxes MUST NOT be able to read the credential in any form,
  encrypted or not.
- The credential MUST NOT appear in prompts, tool results, logs, traces, or execution history.
- Many agent sessions MAY use one credential at the same time.
- Each use of the credential MUST be scoped, limited, revocable, and audited.
- If a feature touches credentials: it MUST include a test that proves an agent cannot read
  them.

Rationale: the credential is the most valuable asset in the system.
If an agent is compromised (e.g. by prompt injection): it has nothing to exfiltrate.

### II. Durable Execution

- All agent work MUST survive process and machine failures.
  It MUST resume from its last durable step.
- The record of agent execution MUST be in the durable-execution platform, not in process
  memory.
- Each step with side effects MUST be safe to retry (idempotent).
- A change to agent execution logic MUST NOT break executions that are running.

Rationale: agents run for a long time and fail in many ways. Durable execution gives recovery,
exact resumption, and an auditable timeline.

### III. Explicit Multi-Agent Composition

- Agents MUST cooperate only through three defined primitives: handoff, transfer, and subagent.
- Each primitive MUST have a versioned contract, a budget, and a cancellation path that reaches
  all descendants.
- Each agent MUST receive only the tools and permissions that its task needs.
- Delegation MUST NOT widen permissions.

Rationale: explicit primitives keep multi-agent behaviour visible, bounded, and cancellable.

### IV. Isolation by Default

- Each action that an agent executes MUST run inside an isolation boundary.
- Supported boundaries: containers and microVMs.
- If work has a higher risk: it MUST run in the stronger boundary.
- A sandbox MUST deny network access, privileges, and resources by default.
  It receives only what its agent needs.
- The same artifact MUST run in each supported boundary.

Rationale: agents execute actions that a model selects. Isolation limits the damage.

### V. Real-Time Human Control

- Users MUST be able to observe and steer each running agent in real time, at each depth of the
  agent tree.
- Each capability MUST be available in the API first.
- The UI and the CLI MUST be clients of the API, with the same control capabilities.
- Control actions MUST be durable (Principle II).

Rationale: autonomy without control is not safe. One API prevents drift between interfaces.

### VI. Efficiency by Budget

- Each component (see Governance, Conventions) MUST have measurable CPU and memory budgets.
- CI MUST measure the budgets. If a regression exceeds the tolerance: the build MUST fail.
- Idle agents MUST NOT hold compute resources.

Rationale: an agent fleet multiplies each byte and each CPU cycle. Budgets make efficiency
testable.

### VII. Test-First and Observable

- Tests MUST be written before the implementation. Tests MUST fail before the implementation
  exists.
- Tests MUST NOT depend on live model calls by default.
- Each component (see Governance, Conventions) MUST emit structured logs, metrics, and traces,
  correlated across agents.
- Telemetry MUST NOT contain secrets.
- If a spec lists a protocol property or a credential property: it MUST have a formal check, with
  at least one seeded defect that makes the check fail.
  - A formal check is a model check, a proof, or a bounded exhaustive check, each at stated
    bounds.
  - A seeded defect is a deliberate bug that only verification and test builds contain.

Rationale: multi-agent, durable systems fail in ways that are not obvious. Tests prove
correctness for the cases that a person wrote. Formal checks cover all cases inside a stated
bound. A seeded defect shows that a check can fail. Telemetry helps diagnose incidents.

### VIII. Externalized Configuration

- Each deployable service MUST satisfy all twelve factors of the Twelve-Factor App
  (12factor.net).
- Secrets, environment-specific values, names, data, and queries MUST NOT be hardcoded.
- Secrets MUST NOT be in the repository (CWE-798).
- Queries MUST use bind parameters. Queries MUST NOT be built by concatenating input
  (CWE-89).
- Code MUST NOT branch on an environment name.
  Each difference in behaviour MUST come from its own configuration value.
- One build artifact MUST run in each environment.

Rationale: the same tested code moves without change through each environment. Secrets stay out
of the repository.

### IX. Modular Vertical Slices

- The system MUST be a set of vertical slices. Each slice is one bounded context.
- Each slice MUST be buildable, testable, and deployable on its own.
- Slices MUST interact only through published, versioned contracts.
- Slices MUST NOT share private code, data stores, or execution queues.
- It MUST be possible to move a slice to its own repository without code changes.

Rationale: the project can grow into distributed microservices without a rewrite.

## Constraints

- **Durable-execution platform**: Temporal (temporal.io).
- **Model provider**: Claude (Anthropic).
- **Isolation runtimes**: containers, and microVMs including Kata Containers.
- **Environments**: exactly three: dev, test, and prod.
  - Credentials, execution history, and data MUST NOT cross environments.
  - dev: the developer's own Claude subscription, for the developer's own use only.
  - test and prod: Anthropic API keys, one key per environment.
    Subscription credentials MUST be rejected.
  - Changes flow dev → test → prod. Prod MUST run only artifacts that passed test.
- **Branding**: the product MUST keep its own branding.
  It MUST NOT present itself as Claude Code or as an Anthropic product.

## Development Workflow

- **Spec-driven**: each feature follows Spec Kit:
  `/speckit-specify` → (`/speckit-clarify`) → `/speckit-plan` → `/speckit-tasks` →
  (`/speckit-analyze`) → `/speckit-implement`.
- **Constitution Check**: each plan MUST pass the Constitution Check against all sections of this
  constitution, before research and again after design.
- **Architecture decisions**: if a decision affects a principle, a constraint, or a contract:
  record it in the OKF bundle (`knowledge/`).
  Use the `okf-generate` skill to write it and the `okf-consume` skill to read it.
  The bundle MUST pass the OKF validator.
- **Complexity**: if a plan deviates from a principle: record the deviation in Complexity
  Tracking, with the simpler alternative and the reason it was rejected.
- **Review**: each pull request review MUST confirm compliance with this constitution.

## Governance

- **Precedence**: this constitution supersedes all other practices in the repository.
  If `AGENTS.md` (imported by `CLAUDE.md`) conflicts with this constitution: this constitution
  applies.
- **Conventions**: the key words MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY are to be
  interpreted as described in RFC 2119 and RFC 8174, when they appear in all capitals.
- **Component**: a deployable framework service, or the sandbox runner.
  The clients of the API (the UI and the CLI) are not components.
  Principles V and IX still apply to the clients.
- **Amendments** require:
  - a pull request with the change and its rationale;
  - an updated Sync Impact Report;
  - a migration plan for affected code and documentation;
  - maintainer approval;
  - an architecture decision in the OKF bundle.
- **Versioning**: semantic versioning.
  - MAJOR: a principle or governance rule is removed or redefined.
  - MINOR: a principle or section is added, or guidance is materially expanded.
  - PATCH: clarifications and wording.
- **Compliance review**: maintainers review this constitution once per minor release.

**Version**: 3.1.0 | **Ratified**: 2026-12-08 | **Last Amended**: 2026-12-11
