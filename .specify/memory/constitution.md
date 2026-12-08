# Temporal Agent Framework Constitution

## Core Principles

### I. Zero-Knowledge Credential Delegation (NON-NEGOTIABLE)

The user delegates a Claude credential (subscription OAuth token, API key, or federated identity)
to the framework once; agents use it but never possess it.

- Credentials MUST be held only by a dedicated credential broker. Agent processes, their tools,
  their sandboxes (containers/microVMs), prompts, tool results, logs, traces, Temporal workflow
  histories, payloads, search attributes, and memos MUST NOT contain the credential or any
  reversible derivative of it.
- Model calls MUST leave agent sandboxes through a broker-controlled egress path that attaches the
  credential at egress. Sandboxes receive at most an opaque, revocable, session-scoped handle.
- Multiple agent sessions MAY share one delegated credential concurrently. The broker MUST
  enforce per-session and per-user scoping, rate/concurrency limits, and immediate revocation, and
  MUST record every use (session, agent, time, model, token usage) in an audit log without the
  secret.
- Credentials MUST be encrypted at rest, never written to Temporal payloads unencrypted, and
  rotated or re-delegated without restarting running sessions.
- Every feature touching authentication MUST include a test proving that an agent with full tool
  access (shell, filesystem, network inside its sandbox) cannot read the credential.

Rationale: the user's token is the most valuable asset in the system; a prompt-injected or
compromised agent must have nothing to exfiltrate.

### II. Durable Orchestration on Temporal

Temporal (temporal.io) is the durable-execution platform and system of record for agent
execution. Each environment (dev, test, prod) uses its own Temporal namespace.

- Every agent session, handoff, task transfer, and subagent run MUST be a Temporal workflow (or
  child workflow); model calls and tool executions MUST be activities with explicit timeouts,
  retry policies, and idempotency keys.
- Workflow code MUST be deterministic; all non-determinism (time, randomness, I/O, model output)
  MUST go through activities or Temporal SDK primitives. Workflow changes MUST use Temporal
  versioning/patching and MUST pass replay tests against recorded histories.
- Large or sensitive data (transcripts, files, artifacts) MUST be stored outside workflow history
  and referenced by ID; payloads MUST pass through an encrypting payload codec.
- Long-running sessions MUST use continue-as-new before history-size limits are approached.

Rationale: durable execution gives crash recovery, exact resumption, and an auditable timeline of
every agent decision without bespoke state machines.

### III. Composable Multi-Agent Topology

Agents compose through three explicit, typed primitives — never through ad-hoc shared state.

- **Handoff**: control of a conversation moves from one agent to another with a defined context
  contract; the receiving agent becomes the active agent.
- **Transfer**: a task (with inputs, constraints, and a result contract) is assigned to one or
  more agents that run independently and report results back.
- **Subagent**: a parent agent spawns a child with a narrowed tool set, budget, and context; the
  child's lifetime is bounded by the parent's.
- Each primitive MUST have a versioned schema, a cancellation path that propagates to all
  descendants, a token/time budget, and lineage (parent/child IDs) recorded in the audit trail.
- Built-in tools MUST be declared with explicit schemas and permission levels; agents receive the
  least-privilege tool set required for their task, and delegation can only narrow, never widen,
  permissions.

Rationale: explicit primitives keep multi-agent behaviour inspectable, cancellable, and bounded.

### IV. Isolated, Portable Execution

- Agent tool execution MUST run in an isolation boundary: OCI containers by default, microVMs for
  untrusted or high-risk workloads. Supported microVM-backed runtimes are Kata Containers (an
  OCI-compatible runtime that runs each pod/container in a lightweight VM) and direct microVMs
  (e.g. Firecracker-class). The runtime MUST be pluggable behind one sandbox interface with
  identical behaviour contracts, selectable per agent or per workload class.
- Sandboxes MUST be default-deny for network egress (allow-listed per agent), run as non-root
  with read-only base images, and have CPU, memory, disk, and process limits.
- The agent runtime artifacts MUST be minimal, reproducible images with pinned dependencies and
  an SBOM; the same OCI artifact MUST run unchanged under a standard container runtime, under Kata
  Containers, and in a direct microVM.

Rationale: agents execute model-chosen actions; isolation limits blast radius and portability
keeps deployment choices open.

### V. Real-Time Human Control with Interface Parity

- Users MUST be able to observe and steer running agents in real time: stream output and events,
  send messages, approve/deny tool calls, pause, resume, cancel, and redirect (handoff/transfer)
  at any depth of the agent tree.
- Control operations MUST map to Temporal signals, queries, and updates, so they are durable and
  survive worker restarts.
- The API is the source of truth: every capability MUST be exposed through a versioned API first;
  the CLI and UI MUST be clients of that API and MUST reach feature parity for control
  operations. The CLI MUST support JSON output for scripting.
- Interactive control latency (command issued → acknowledged by the target agent) MUST have a
  defined budget per release and be measured in tests.

Rationale: autonomy without control is unsafe; a single API surface prevents interface drift.

### VI. Resource Efficiency by Budget

- Every long-running component (broker, workers, agent runtime, control plane, UI backend) MUST
  have documented CPU and memory budgets (idle and per-active-session) in its plan.
- Performance-critical paths MUST be implemented in a compiled language with a mature Temporal
  SDK; additional runtimes or dependencies MUST be justified in the plan's Complexity Tracking.
- CI MUST run benchmarks for budgeted components; a regression beyond the tolerance stated in the
  plan fails the build unless an approved amendment to the budget is recorded.
- Idle agents MUST consume no CPU and minimal memory: suspended state lives in Temporal, not in
  resident processes.

Rationale: agent fleets multiply every byte and cycle; budgets make efficiency testable instead
of aspirational.

### VII. Test-First and Observable

- Tests are written before implementation and must fail first: contract tests for every API,
  primitive schema, and sandbox interface; Temporal replay tests for every workflow; integration
  tests for credential isolation and multi-agent cancellation.
- Model behaviour in tests MUST be stubbed or recorded by default; live model tests are opt-in,
  budgeted, run in the test environment with its API key, and never use a subscription token.
- All components MUST emit structured logs, metrics, and OpenTelemetry traces correlated by
  workflow, session, and agent IDs; telemetry MUST be scrubbed of secrets and is covered by the
  Principle I leak test.

Rationale: multi-agent, durable systems fail in non-obvious ways; tests and traces are how
correctness is proven and incidents are diagnosed.

## Security, Compliance, and Provider Constraints

- **Branding**: the product MUST keep its own branding and MUST NOT present itself as Claude Code
  or an Anthropic product; "Powered by Claude"-style references follow Anthropic's published
  branding guidelines.
- **Model usage**: model IDs, effort, and thinking settings MUST be configuration, not code;
  defaults follow current Anthropic guidance and are reviewed at each minor release.
- **Supply chain**: dependencies are pinned, scanned, and licensed compatibly; secrets never enter
  the repository (see AGENTS.md).
- **Threat model**: features that add tools, egress, or credential paths MUST update the threat
  model and include prompt-injection and data-exfiltration test cases.

## Environments and Credential Sources

The development life-cycle has exactly three environments: **dev**, **test**, and **prod**.

| Environment | Purpose | Claude credential |
| --- | --- | --- |
| dev | Local and individual development | The developer's own Claude subscription |
| test | CI, integration, live-model, and pre-release validation | Anthropic API key (test) |
| prod | Production workloads | Anthropic API key (prod) |

- **Isolation**: each environment MUST have its own Temporal namespace, credential broker store,
  configuration, and telemetry tagging. No credential, workflow history, or data MAY cross
  environments.
- **dev**: the broker accepts only the developer's own subscription OAuth token (for example from
  `claude setup-token`), delegated by that developer to their own dev environment. It MUST NOT be
  shared with other people, CI, or any other environment.
- **test and prod**: the broker accepts only Anthropic API keys, a separate key per environment
  (separate Console workspaces are recommended). Subscription tokens MUST be rejected.
- **Enforcement**: the allowed credential types are environment configuration enforced by the
  broker at startup and on every delegation; a broker started with a disallowed credential type
  MUST fail closed. A contract test MUST prove that test and prod refuse subscription tokens.
- Principle I (zero-knowledge delegation) applies identically in every environment.
- **Promotion**: changes flow dev → test → prod. Only artifacts that passed every test-environment
  gate MAY be deployed to prod; prod deploys the same immutable artifacts that were tested.

## Repository and Directory Path Conventions

The repository is a monorepo organized by **vertical slices**: each slice is one bounded context
that owns its domain logic, Temporal workflows, data, API contract, tests, and deployment. The
layout MUST let any slice be extracted into its own repository and deployed as an independent
microservice without code changes beyond dependency coordinates.

```text
/
├── AGENTS.md, CLAUDE.md           # agent guidance (CLAUDE.md imports AGENTS.md)
├── .specify/, .claude/            # Spec Kit and agent tooling
├── knowledge/                     # OKF bundle: arc42 architecture + decisions
├── specs/<NNN>-<slug>/            # Spec Kit feature artifacts (spec, plan, tasks, contracts)
├── services/<service>/            # one vertical slice = one independently deployable service
│   ├── service.yaml               # manifest: owner, purpose, task queues, Nexus endpoints,
│   │                              #   API versions, CPU/RAM budgets, dependencies
│   ├── api/v<N>/                  # the slice's published contract (e.g. protobuf/OpenAPI)
│   ├── cmd/<binary>/              # process entrypoints (workers, servers)
│   ├── internal/                  # private code: domain/, workflows/, activities/, adapters/
│   ├── tests/                     # contract/, integration/, replay/, bench/
│   ├── deploy/                    # base/ + overlays/{dev,test,prod}/
│   ├── CHANGELOG.md
│   └── README.md
├── libs/<lib>/                    # shared technical libraries only (no domain logic)
├── apps/<app>/                    # API clients: ui/, cli/
├── deploy/                        # platform: Temporal, networking, runtimes per environment
│   └── environments/{dev,test,prod}/
└── tools/                         # repository tooling and CI scripts
```

- **Naming**: directory and file names are lowercase kebab-case, with no spaces. A service name is
  a bounded-context noun (for example `credential-broker`, `agent-runtime`, `control-api`,
  `sandbox-manager`) and is used unchanged for its directory, image, `service.yaml` name,
  telemetry `service.name`, and Temporal identifiers. Environment names are exactly `dev`,
  `test`, and `prod`.
- **One owner per slice**: every service has exactly one directory under `services/`, one
  `service.yaml`, its own version and `CHANGELOG.md`, and its own data store. Services MUST NOT
  share databases, tables, or Temporal task queues.
- **Dependency direction**:
  - A service MAY depend on `libs/` and on other services' published contracts (`api/v<N>/` or
    clients generated from them). It MUST NOT import another service's `internal/`, `cmd/`,
    `tests/`, or `deploy/`.
  - `libs/` MUST NOT depend on `services/` or `apps/` and MUST NOT contain domain logic. A library
    is versioned and changed as if it were an external package.
  - `apps/` (UI, CLI) MUST depend only on published service contracts (Principle V).
  - CI MUST enforce these rules with an import-boundary check; a violation fails the build.
- **Contracts**: a slice's API lives in `services/<service>/api/v<N>/`. Breaking changes require a
  new `v<N+1>` directory served alongside the previous version until all consumers migrate.
  Generated code is written under a `gen/` directory, never edited by hand, and is reproducible
  from the contract.
- **Temporal identifiers**: namespaces are `<project>-<env>`; task queues, workflow types, and
  activity types are prefixed with `<service>.` (for example `agent-runtime.sessions`). A
  service MUST NOT poll, start, signal, or query another service's workflows or task queues
  directly; cross-service calls go through Temporal Nexus endpoints or the versioned API, both
  declared in `service.yaml`.
- **Extraction readiness**: CI MUST build, test, and package each service in isolation from its
  own directory (plus `libs/` and published contracts). A service's internal layout MUST be the
  same whether it lives in this monorepo or in its own repository.
- **Configuration and deployment**: each service's deployment lives in its `deploy/` with one
  overlay per environment; platform-wide resources live in `deploy/environments/<env>/`.
  Configuration files hold references to secrets, never secret values.
- **Specs and documentation**: Spec Kit features live in `specs/<NNN>-<slug>/`, matching the
  feature branch name, and each plan MUST list the `services/`, `libs/`, and `apps/` paths it
  touches. Each service MUST be documented as a building block in arc42 section 5 of the OKF
  bundle; adding, splitting, merging, or extracting a service MUST be recorded as an architecture
  decision in `knowledge/architecture/decisions/`.
- **New top-level directories** require a constitution amendment.

## Development Workflow and Quality Gates

- **Spec-driven**: all features follow Spec Kit: `/speckit-specify` → (`/speckit-clarify`) →
  `/speckit-plan` → `/speckit-tasks` → (`/speckit-analyze`) → `/speckit-implement`, on a numbered
  feature branch created by the git extension. The plan's Constitution Check MUST pass before
  Phase 0 research and again after design.
- **Architecture documentation**: decisions that affect principles, budgets, or interfaces MUST be
  recorded as architecture decisions in the OKF bundle (`knowledge/architecture/decisions/`) and
  reflected in the relevant arc42 section (`knowledge/architecture/`). The vendored OKF skills
  MUST be used:
  - `okf-generate` (`.claude/skills/okf-generate/`) to create, update, migrate, repair, or verify
    any document in `knowledge/`, following its rules: only sourced facts, `sources` with `[^id]`
    footnotes, honest `generated.by`, no self-added `verified`, and updated `index.md`/`log.md`.
  - `okf-consume` (`.claude/skills/okf-consume/`) to answer questions from the bundle, reporting
    each concept's trust tier, status, and freshness.
  - Every change to `knowledge/` MUST pass
    `python3 .claude/skills/okf-generate/scripts/validate.py knowledge` with no errors.
- **Review gates**: every change requires passing CI in the test environment (unit, contract,
  replay, integration, leak, benchmark, import-boundary, and per-service isolated-build checks)
  and a review that explicitly checks compliance with Principles I–VII, the environment rules,
  and the path conventions before promotion to prod.
- **Complexity**: any deviation from a principle MUST be recorded in the plan's Complexity
  Tracking table with the simpler alternative that was rejected and why.

## Governance

- This constitution supersedes all other practices and guidance in the repository. `AGENTS.md`
  (imported by `CLAUDE.md`) is the runtime development guidance and MUST NOT contradict it.
- **Amendments** require: a written proposal (pull request) stating the change and its rationale,
  an updated Sync Impact Report, a migration plan for affected code and docs, and maintainer
  approval. The amendment is recorded as an architecture decision in the OKF bundle.
- **Versioning** follows semantic versioning: MAJOR for removing or redefining a principle or
  governance rule; MINOR for adding a principle or section or materially expanding guidance;
  PATCH for clarifications and wording.
- **Compliance review**: every plan runs the Constitution Check; every pull request review
  confirms compliance; the constitution is reviewed at least once per minor release.

**Version**: 2.0.0 | **Ratified**: 2026-12-08 | **Last Amended**: 2026-12-08
