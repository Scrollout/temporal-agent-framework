<!--
Source material, not governance.
This file keeps the detail removed from the constitution in the v3.0.0 rework (2026-12-08).
Use it as input for /speckit-specify, /speckit-plan, and architecture decisions.
Rules here are NOT in force. The constitution (.specify/memory/constitution.md) is in force.
Delete a part of this file when a spec, plan, or architecture decision covers it.
-->

# Extracted detail: constitution draft v2.1.0

## Core Principles

### I. Zero-Knowledge Credential Delegation (NON-NEGOTIABLE)

The user delegates one Claude credential to the framework.
Agents use the credential. Agents never hold it.
The credential type depends on the environment: see Environments and Credential Sources.

- Only the credential broker MUST hold the credential.
- These MUST NOT contain the credential or any reversible derivative of it:
  agent processes, agent tools, sandboxes, prompts, tool results, logs, traces,
  Temporal workflow histories, payloads, search attributes, and memos.
- Model calls MUST leave the sandbox through an egress path that the broker controls.
  The broker attaches the credential at egress.
- A sandbox MAY receive an opaque handle. The handle MUST be revocable and scoped to one session.
- Many agent sessions MAY share one credential at the same time.
- The broker MUST enforce scope per session and per user, rate limits, and concurrency limits.
- The broker MUST revoke a credential immediately on request.
- The broker MUST write each use to an audit log: session, agent, time, model, and token usage.
  The audit log MUST NOT contain the credential.
- Credentials MUST be encrypted at rest.
- Credentials MUST NOT go into Temporal payloads unencrypted.
- Rotation and re-delegation MUST NOT require a restart of running sessions.
- If a feature touches authentication: it MUST include a test that proves this.
  An agent with full tool access (shell, file system, network in its sandbox) cannot read the
  credential.

Rationale: the credential is the most valuable asset in the system.
If an agent is compromised (e.g. by prompt injection): it has nothing to exfiltrate.

### II. Durable Orchestration on Temporal

Temporal (temporal.io) is the durable-execution platform.
Temporal is the system of record for agent execution.
Each environment (dev, test, prod) has its own Temporal namespace.

- Each agent session, handoff, task transfer, and subagent run MUST be a Temporal workflow or
  child workflow.
- Each model call and each tool execution MUST be an activity.
- Each activity MUST have an explicit timeout, a retry policy, and an idempotency key.
- Workflow code MUST be deterministic.
- All non-determinism MUST go through activities or Temporal SDK primitives.
  E.g. time, random values, I/O, model output → activity or SDK primitive.
- A workflow change MUST use Temporal versioning or patching.
- A workflow change MUST pass replay tests against recorded histories.
- Large or sensitive data MUST stay outside workflow history. Workflows refer to it by ID.
  E.g. transcripts, files, artifacts → external store + ID in history.
- Payloads MUST pass through an encrypting payload codec.
- If a session runs for a long time: it MUST use continue-as-new before the history-size limit.

Rationale: durable execution gives crash recovery, exact resumption, and an auditable timeline
of each agent decision. No custom state machines are necessary.

### III. Composable Multi-Agent Topology

Agents compose only through three typed primitives.
Agents MUST NOT compose through ad-hoc shared state.

- **Handoff**: control of a conversation moves from one agent to a different agent.
  A context contract defines what moves. The receiving agent becomes the active agent.
- **Transfer**: one or more agents receive a task with inputs, constraints, and a result
  contract. Each agent runs independently and reports its result back.
- **Subagent**: a parent agent starts a child agent with a narrower tool set, budget, and
  context. The child stops when the parent stops.
- Each primitive MUST have a versioned schema.
- Each primitive MUST have a cancellation path. A cancellation MUST reach all descendants.
- Each primitive MUST have a token budget and a time budget.
- The audit trail MUST record lineage for each primitive (parent ID, child ID).
- Each built-in tool MUST have an explicit schema and a permission level.
- An agent MUST receive only the tools that its task needs (least privilege).
- Delegation MAY narrow permissions. Delegation MUST NOT widen permissions.

Rationale: explicit primitives keep multi-agent behaviour visible, cancellable, and bounded.

### IV. Isolated, Portable Execution

- Agent tool execution MUST run inside an isolation boundary.
- The default boundary is an OCI container.
- If a workload is untrusted or high risk: it MUST run in a microVM.
- Supported microVM runtimes:
  - Kata Containers: an OCI-compatible runtime that runs each pod or container in a lightweight VM.
  - Direct microVMs, e.g. Firecracker-class.
- All runtimes MUST sit behind one sandbox interface with the same behaviour contract.
- The runtime MUST be selectable per agent or per workload class.
- Network egress from a sandbox MUST be denied by default. Allowed destinations are listed per
  agent.
- Sandboxes MUST run as non-root, with read-only base images.
- Sandboxes MUST have CPU, memory, disk, and process limits.
- Agent runtime images MUST be minimal and reproducible, with pinned dependencies and an SBOM.
- The same OCI artifact MUST run without change in a standard container runtime, in Kata
  Containers, and in a direct microVM.

Rationale: agents execute actions that a model selects. Isolation limits the blast radius.
Portability keeps deployment options open.

### V. Real-Time Human Control with Interface Parity

- Users MUST be able to observe and steer running agents in real time, at each depth of the
  agent tree. Required operations:
  stream output and events, send messages, approve or deny tool calls, pause, resume, cancel,
  and redirect (handoff or transfer).
- Each control operation MUST map to a Temporal signal, query, or update.
  Control operations then survive worker restarts.
- The API is the source of truth. Each capability MUST be in a versioned API first.
- The CLI and the UI MUST be clients of the API.
- The CLI and the UI MUST have the same control operations as the API.
- The CLI MUST support JSON output for scripts.
- Each release MUST define a budget for control latency.
  Control latency: command sent → command acknowledged by the target agent.
- Tests MUST measure control latency against the budget.

Rationale: autonomy without control is not safe. One API surface prevents drift between
interfaces.

### VI. Resource Efficiency by Budget

- The plan of each long-running component MUST document its CPU and memory budgets:
  idle, and per active session.
  E.g. broker, workers, agent runtime, control plane, UI backend.
- Performance-critical paths MUST use a compiled language that has a mature Temporal SDK.
- If a plan adds a runtime or dependency: the plan MUST justify it in Complexity Tracking.
- CI MUST run benchmarks for each budgeted component.
- If a regression is larger than the tolerance in the plan: the build fails.
  Exception: an approved budget amendment is recorded.
- Idle agents MUST use no CPU and minimal memory.
  Suspended state stays in Temporal, not in resident processes.

Rationale: an agent fleet multiplies each byte and each CPU cycle. Budgets make efficiency
testable.

### VII. Test-First and Observable

- Write tests before the implementation. Tests MUST fail before the implementation exists.
- Required tests:
  - Contract tests: each API, each primitive schema, and the sandbox interface.
  - Replay tests: each Temporal workflow.
  - Integration tests: credential isolation and multi-agent cancellation.
- Tests MUST stub or replay recorded model behaviour by default.
- Live model tests are opt-in and budgeted.
- Live model tests MUST run in the test environment with its API key.
- Live model tests MUST NOT use a subscription token.
- All components MUST emit structured logs, metrics, and OpenTelemetry traces.
- Telemetry MUST carry workflow, session, and agent IDs for correlation.
- Telemetry MUST NOT contain secrets. The Principle I leak test covers telemetry.

Rationale: multi-agent, durable systems fail in ways that are not obvious. Tests prove
correctness. Traces help diagnose incidents.

### VIII. Externalized Configuration and Reusable Code

Write code one time and reuse it across services and environments.
All values that change between deployments stay outside the code.
This principle implements Twelve-Factor App factor III (Config): strict separation of config
from code. All twelve factors apply: see Twelve-Factor App Compliance.

- These MUST NOT be hardcoded as literals in source code:
  - **Secrets**: credentials, keys, tokens, certificates.
    Code receives only secret references. The secret store or the credential broker (Principle I)
    resolves them at runtime.
    Secrets MUST NOT be in source, config files, images, tests, fixtures, or logs
    (CWE-798; OWASP Secrets Management Cheat Sheet).
  - **Values**: endpoints, hosts, ports, URLs, Temporal namespaces, timeouts, retry policies,
    limits, budgets, model IDs and model settings, and feature flags.
  - **Names**: service, task queue, workflow, activity, topic, bucket, table, and resource names.
    Names come from configuration. Do not repeat names as string literals.
  - **Data**: reference data, seed data, policies, and allow-lists.
    Keep them in versioned data files with schemas. Load them at runtime.
  - **Queries**: keep query text in versioned query files or in a data-access layer.
    Use bind parameters only. Never build a query by concatenating input values
    (CWE-89; OWASP SQL Injection Prevention Cheat Sheet).
- Each service MUST declare one typed configuration schema. Document it next to the service.
- Store configuration in environment variables (factor III).
- Code MUST NOT branch on an environment name. E.g. `if ENV == "prod"` → not allowed.
  Each behaviour difference comes from its own configuration value.
- An environment name MAY exist as configuration. Use it only as a label for logs, metrics,
  and traces.
- Validate configuration at startup.
- If a value is missing or invalid: the process MUST stop at startup (fail fast).
- A default in code is allowed only if the value is safe and the same in every environment.
- Use named constants only for true invariants. E.g. protocol constants, units, schema versions.
- Magic numbers and magic strings are not allowed.
- One build artifact runs in dev, test, and prod.
  Behaviour changes only through configuration and secret references.
- Domain logic MUST depend on interfaces (ports). Infrastructure is injected through adapters.
  Domain logic is then reusable and testable without real infrastructure.
- Reuse shared behaviour. Do not copy it.
  Technical code → `libs/`. Domain capability → published service contract.
- CI MUST run secret scanning on each change. If a secret is found: the build fails.

Rationale: the same tested code moves without change through dev, test, and prod, and across
services. Secrets stay out of the repository. Environment-specific defects decrease.

## Twelve-Factor App Compliance

Each service (each directory under `services/`) is one app in the sense of the Twelve-Factor App
(12factor.net). Each service MUST satisfy all twelve factors.
The table maps each factor to the rules in this constitution.

| # | Factor (12factor.net) | Rule in this constitution |
| --- | --- | --- |
| I | Codebase: one codebase tracked in revision control, many deploys | Repository and Directory Path Conventions |
| II | Dependencies: explicitly declare and isolate dependencies | Factor II below; Principle IV |
| III | Config: store config in the environment | Principle VIII |
| IV | Backing services: treat backing services as attached resources | Factor IV below |
| V | Build, release, run: strictly separate build and run stages | Factor V below; Environments (Promotion) |
| VI | Processes: execute the app as one or more stateless processes | Factor VI below; Principle VI |
| VII | Port binding: export services via port binding | Factor VII below |
| VIII | Concurrency: scale out via the process model | Factor VIII below |
| IX | Disposability: maximize robustness with fast startup and graceful shutdown | Factor IX below; Principle II |
| X | Dev/prod parity: keep development, staging, and production as similar as possible | Factor X below; Environments |
| XI | Logs: treat logs as event streams | Factor XI below; Principle VII |
| XII | Admin processes: run admin/management tasks as one-off processes | Factor XII below |

- **I. Codebase**: the codebase of a service is its directory under `services/`.
  One codebase per service. Many deploys (dev, test, prod) come from the same codebase.
  Code that two or more services use MUST be in `libs/` and MUST be consumed as a declared,
  versioned dependency.
- **II. Dependencies**: each service MUST declare all dependencies explicitly, with pinned
  versions (manifest and lock file).
  A service MUST NOT depend on system-wide packages or tools that it does not declare.
  The service image isolates the dependencies.
- **III. Config**: see Principle VIII.
- **IV. Backing services**: Temporal, databases, queues, object stores, the secret store, and the
  model API are attached resources.
  Each one is located by a URL or address in configuration and accessed through credentials or
  secret references in configuration.
  Code MUST NOT distinguish local and third-party backing services.
  A backing service MUST be replaceable through a configuration change only.
- **V. Build, release, run**:
  - Build: converts the codebase into an immutable artifact (image).
  - Release: combines one build with the configuration of one environment.
    Each release MUST have a unique ID. A release MUST NOT be changed after creation.
    A change → a new release.
  - Run: starts processes from a release.
  - Code MUST NOT be changed at runtime.
- **VI. Processes**: service processes MUST be stateless and share nothing.
  Persistent state MUST be in a backing service (e.g. Temporal, a database).
  Do not rely on local memory or disk across requests. Do not use sticky sessions.
- **VII. Port binding**: each service MUST be self-contained.
  It exports HTTP or gRPC by binding to a port. The port comes from configuration.
  A service MUST NOT depend on runtime injection into an external web server.
- **VIII. Concurrency**: scale out by adding processes, per process type.
  E.g. API server processes, Temporal worker processes.
  Processes MUST NOT daemonize or write PID files. The platform process manager supervises them.
- **IX. Disposability**:
  - Processes MUST start fast.
  - On SIGTERM: a process MUST shut down gracefully.
    E.g. an API server stops accepting requests and finishes current requests.
    E.g. a Temporal worker stops polling and lets running activities finish or time out.
  - Processes MUST be robust against sudden termination.
    Temporal retries activities; activities are idempotent (Principle II).
- **X. Dev/prod parity**:
  - Keep the time gap, the personnel gap, and the tools gap between dev, test, and prod small.
  - Use the same types and versions of backing services in dev, test, and prod.
    E.g. the same Temporal version and the same database engine.
  - Do not replace a backing service in dev with a lightweight alternative.
  - Differences between environments come only from configuration (Principle VIII).
- **XI. Logs**: each process writes its logs as an unbuffered event stream to stdout.
  A process MUST NOT write or manage log files. The execution environment captures and routes
  the stream. Logs are structured and contain no secrets (Principle VII).
- **XII. Admin processes**: run admin tasks (e.g. database migrations, one-off scripts) as
  one-off processes.
  Run them in the same environment as the regular processes of the release: same codebase, same
  release, same configuration.
  Admin code is part of the codebase of the service.

## Security, Compliance, and Provider Constraints

- **Branding**: the product MUST keep its own branding.
  The product MUST NOT present itself as Claude Code or as an Anthropic product.
  "Powered by Claude"-style references follow Anthropic's published branding guidelines.
- **Model usage**: model IDs, effort, and thinking settings are configuration (Principle VIII).
  Defaults follow current Anthropic guidance. Review the defaults at each minor release.
- **Supply chain**: pin, scan, and license-check all dependencies.
  Secrets never enter the repository (see AGENTS.md).
- **Threat model**: if a feature adds tools, egress, or credential paths: update the threat model.
  Add test cases for prompt injection and data exfiltration.

## Environments and Credential Sources

The development life cycle has exactly three environments: **dev**, **test**, and **prod**.

| Environment | Purpose | Claude credential |
| --- | --- | --- |
| dev | Local and individual development | The developer's own Claude subscription |
| test | CI, integration, live-model, and pre-release validation | Anthropic API key (test) |
| prod | Production workloads | Anthropic API key (prod) |

- **Isolation**: each environment MUST have its own Temporal namespace, credential broker store,
  configuration, and telemetry tags.
  Credentials, workflow histories, and data MUST NOT cross environments.
- **dev**: the broker accepts only the developer's own subscription OAuth token
  (e.g. from `claude setup-token`). The developer delegates it to their own dev environment only.
  The token MUST NOT be shared with other people, with CI, or with other environments.
- **test and prod**: the broker accepts only Anthropic API keys.
  Each environment has its own key. Separate Console workspaces are recommended.
  The broker MUST reject subscription tokens.
- **Enforcement**: allowed credential types are environment configuration.
  The broker enforces them at startup and at each delegation.
  If the broker starts with a credential type that is not allowed: it MUST fail closed.
  A contract test MUST prove that test and prod reject subscription tokens.
- Principle I applies the same way in each environment.
- **Promotion**: changes flow dev → test → prod.
  Only artifacts that passed all test-environment gates MAY go to prod.
  Prod deploys the same immutable artifacts that were tested.

## Repository and Directory Path Conventions

The repository is a monorepo of **vertical slices**.
A slice is one bounded context. It owns its domain logic, Temporal workflows, data,
API contract, tests, and deployment.
It MUST be possible to move any slice to its own repository and deploy it as an independent
microservice. Only dependency coordinates change.

```text
/
├── AGENTS.md, CLAUDE.md           # agent guidance (CLAUDE.md imports AGENTS.md)
├── .specify/, .claude/            # Spec Kit and agent tooling
├── knowledge/                     # OKF bundle: arc42 architecture + decisions
├── specs/<NNN>-<slug>/            # Spec Kit feature artifacts (spec, plan, tasks, contracts)
├── services/<service>/            # one vertical slice = one independently deployable service
│   ├── service.yaml               # manifest: owner, purpose, task queues, Nexus endpoints,
│   │                              #   API versions, CPU/RAM budgets, dependencies
│   ├── api/v<N>/                  # the published contract of the slice (e.g. protobuf/OpenAPI)
│   ├── cmd/<binary>/              # process entry points (workers, servers)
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

- **Naming**: directory and file names are lowercase kebab-case, without spaces.
  - A service name is a bounded-context noun.
    E.g. `credential-broker`, `agent-runtime`, `control-api`, `sandbox-manager`.
  - Use the service name without change for its directory, image, `service.yaml` name,
    telemetry `service.name`, and Temporal identifiers.
  - Environment names are exactly `dev`, `test`, and `prod`.
- **One owner per slice**: each service has exactly one directory under `services/` and one
  `service.yaml`.
  Each service has its own version, its own `CHANGELOG.md`, and its own data store.
  Services MUST NOT share databases, tables, or Temporal task queues.
- **Dependency direction**:
  - A service MAY depend on `libs/` and on published contracts of other services
    (`api/v<N>/` or clients generated from them).
  - A service MUST NOT import `internal/`, `cmd/`, `tests/`, or `deploy/` of a different service.
  - `libs/` MUST NOT depend on `services/` or `apps/`.
  - `libs/` MUST NOT contain domain logic. Version and change a library like an external package.
  - `apps/` (UI, CLI) MUST depend only on published service contracts (Principle V).
  - CI MUST enforce these rules with an import-boundary check. A violation fails the build.
- **Contracts**: the API of a slice is in `services/<service>/api/v<N>/`.
  - If a change breaks compatibility: add a new `v<N+1>` directory.
    Serve it next to the previous version until all consumers migrate.
  - Write generated code under `gen/`. Do not edit it by hand. It MUST be reproducible from the
    contract.
- **Temporal identifiers**:
  - Namespace: `<project>-<env>`.
  - Task queues, workflow types, and activity types start with `<service>.`
    E.g. `agent-runtime.sessions`.
  - A service MUST NOT poll, start, signal, or query the workflows or task queues of a different
    service.
  - Cross-service calls go through Temporal Nexus endpoints or the versioned API.
    Declare both in `service.yaml`.
- **Extraction readiness**: CI MUST build, test, and package each service in isolation.
  Inputs: the service directory, `libs/`, and published contracts.
  The internal layout of a service MUST be the same in this monorepo and in its own repository.
- **Configuration and deployment**: the deployment of each service is in its `deploy/`
  directory, with one overlay per environment.
  Platform-wide resources are in `deploy/environments/<env>/`.
  Configuration files contain references to secrets, never secret values.
- **Specs and documentation**:
  - Spec Kit features are in `specs/<NNN>-<slug>/`. The name matches the feature branch.
  - Each plan MUST list the `services/`, `libs/`, and `apps/` paths that it changes.
  - Each service MUST be documented as a building block in arc42 section 5 of the OKF bundle.
  - If a service is added, split, merged, or extracted: record an architecture decision in
    `knowledge/architecture/decisions/`.
- **New top-level directories** require a constitution amendment.

## Development Workflow and Quality Gates

- **Spec-driven**: all features follow Spec Kit, on a numbered feature branch from the git
  extension:
  `/speckit-specify` → (`/speckit-clarify`) → `/speckit-plan` → `/speckit-tasks` →
  (`/speckit-analyze`) → `/speckit-implement`.
  The Constitution Check in the plan MUST pass before Phase 0 research and again after design.
- **Architecture documentation**:
  - If a decision affects principles, budgets, or interfaces: record it as an architecture
    decision in `knowledge/architecture/decisions/`.
    Update the related arc42 section in `knowledge/architecture/`.
  - Use the vendored OKF skills:
    - `okf-generate` (`.claude/skills/okf-generate/`): create, update, migrate, repair, or
      verify a document in `knowledge/`. Follow its rules: only sourced facts, `sources` with
      `[^id]` footnotes, honest `generated.by`, no self-added `verified`, updated `index.md` and
      `log.md`.
    - `okf-consume` (`.claude/skills/okf-consume/`): answer questions from the bundle.
      Report the trust tier, status, and freshness of each concept.
  - Each change to `knowledge/` MUST pass this command with no errors:
    `python3 .claude/skills/okf-generate/scripts/validate.py knowledge`
- **Review gates**: before promotion to prod, each change MUST:
  - pass CI in the test environment: unit, contract, replay, integration, leak, benchmark,
    import-boundary, per-service isolated-build, and secret-scan checks;
  - pass a review that checks compliance with Principles I–VIII, the Twelve-Factor rules, the
    environment rules, and the path conventions.
- **Complexity**: if a plan deviates from a principle: record it in Complexity Tracking.
  State the simpler alternative and why it was rejected.

## Governance

- **Precedence**: this constitution supersedes all other practices and guidance in the
  repository.
  `AGENTS.md` (imported by `CLAUDE.md`) is the runtime development guidance.
  `AGENTS.md` MUST NOT contradict this constitution.
- **Conventions**: the key words MUST, MUST NOT, SHOULD, SHOULD NOT, and MAY are to be
  interpreted as described in RFC 2119 and RFC 8174, when they appear in all capitals.
- **Amendments** require:
  - a written proposal (pull request) with the change and its rationale;
  - an updated Sync Impact Report;
  - a migration plan for affected code and documentation;
  - maintainer approval;
  - an architecture decision record in the OKF bundle.
- **Versioning**: semantic versioning.
  - MAJOR: a principle or governance rule is removed or redefined.
  - MINOR: a principle or section is added, or guidance is materially expanded.
  - PATCH: clarifications and wording.
- **Compliance review**:
  - Each plan runs the Constitution Check.
  - Each pull request review confirms compliance.
  - Review this constitution at least one time per minor release.

**Version**: 2.1.0 | **Ratified**: 2026-12-08 | **Last Amended**: 2026-12-08
