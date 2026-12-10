---
type: Architecture Decision
title: "ADR-0018: Components and the scope of telemetry"
description: "A component is a deployable framework service or the sandbox runner; the UI and the CLI are not components, and the sandbox runner meets the telemetry rule through agent-runtime, not by its own export."
tags: [adr, constitution, telemetry, observability, budgets, metrics]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:38:57Z" }
sources:
  - id: constitution-v3-0-1
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md
    title: "Constitution v3.0.1: principles V to IX, Conventions defines component (service or sandbox runner)"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: spec-fr-016
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/specs/001-tracer-bullet/spec.md?plain=1#L155-L170"
    title: "spec.md FR-011 and FR-016: sandbox denies egress; runner telemetry through agent-runtime"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: plan-constitution-check
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/specs/001-tracer-bullet/plan.md?plain=1#L50-L64"
    title: "plan.md Constitution Check rows VII and IX: runner exports nothing, clients emit no telemetry"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: research-r6
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/specs/001-tracer-bullet/research.md?plain=1#L110-L150"
    title: "research.md R6 Sandbox: network policy allows egress only to the credential broker"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: sandbox-activity
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/services/agent-runtime/internal/activities
    title: "agent-runtime activities sandbox.rs and metrics.rs: runner step in the run span, per-activity metrics"
    last_modified: "2026-12-09T18:48:36+02:00"
  - id: service-yaml
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/services
    title: "service.yaml of agent-runtime, control-api, credential-broker: budget files only for the three services"
  - id: owner-decision-t170
    resource: "decision of the project owner on 2026-12-10 for task T170 (specs/001-tracer-bullet/tasks.md): option (a), accept ADR-0018 with metrics without run ID and without exemplars; session notes, not stored in the repository"
    title: "Owner decision 2026-12-10, T170: accept ADR-0018; metrics without run ID or exemplars"
  - id: otel-sdk-0-33-1
    resource: https://github.com/open-telemetry/opentelemetry-rust/tree/372ebbc74d4dba71bb9820732f57f7316b4e7a1e/opentelemetry-sdk/src/metrics
    title: "opentelemetry_sdk 0.33.1 src/metrics (internal/*.rs, data/mod.rs): aggregators export empty exemplar lists"
    last_modified: "2026-10-08T14:57:26Z"
  - id: telemetry-check
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/03e72554c4b936fbdcff1efc58c2818416b1267d/tools/e2e
    title: "tools/e2e telemetry_check.sh and telemetry_parse.py rule 4: no run ID on a metric data point"
    last_modified: "2026-12-10T15:17:18+02:00"
  - id: cli-telemetry-removal
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/f0c4cbec71906f6fe98cae33ba599d8a328a44c4"
    title: "Commit f0c4cbe (T127, T128): CLI drops its libs/telemetry dependency"
    last_modified: "2026-12-09T18:48:36+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-09 and 2026-12-10: ADR-0018 added as draft, accepted in T170"
---

# Components and the scope of telemetry

The constitution uses "each component" in two rules: CPU and memory budgets (Principle VI) and
telemetry (Principle VII). Version 3.0.1 defines the term. This decision records the definition
and how the sandbox runner meets the telemetry rule.

**Status:** accepted · **Date:** 2026-12-10 (proposed 2026-12-09) · **Decision-makers:** project owner[^owner-decision-t170][^adr-log]

## Context and Problem Statement

* Principles VI and VII say "Each component MUST" have budgets and emit structured logs, metrics,
  and traces. Version 3.0.0 did not define "component".[^constitution-v3-0-1]
* The repository also calls the UI and the CLI components (one Taskfile and CI job each). Read
  literally, the rules then required telemetry and budgets from the clients.[^plan-constitution-check]
* Budget files exist only for the three services.[^service-yaml]
* The sandbox runner is TypeScript and cannot use the Rust `libs/telemetry`. The sandbox network
  policy allows egress only to the credential broker.[^research-r6]

## Considered Options

* Define "component" as a framework service or the sandbox runner; runner telemetry goes through
  agent-runtime
* Keep "component" undefined and record the client exception in the plan's Complexity Tracking
* OpenTelemetry inside the sandbox runner

## Decision Outcome

Chosen option: 'Define "component" as a framework service or the sandbox runner; runner
telemetry goes through agent-runtime', because FR-016 names the framework services and the sandbox
runner and excludes the clients, and the sandbox denies network egress (FR-011).[^spec-fr-016]

* A component is a deployable framework service, or the sandbox runner. The clients of the API
  (the UI and the CLI) are not components. Principles V and IX still apply to the
  clients.[^constitution-v3-0-1]
* FR-016 names the framework services and the sandbox runner, and excludes the
  clients.[^spec-fr-016]
* The sandbox runner exports no telemetry itself, because the sandbox denies network egress
  (FR-011). agent-runtime reads the runner's JSON-line events and emits them as logs, metrics, and
  spans of the run.[^spec-fr-016]
* In code, agent-runtime runs each runner step inside the run's span, logs "runner done" and
  "runner reported an error" with the run ID, and counts each activity's executions and
  duration. It does not log output chunks or lines that are not runner events, because they can
  hold data.[^sandbox-activity]

Metrics stay without a run ID; they correlate to runs through traces and logs, not through
exemplars.[^owner-decision-t170]

The constitution amendment is a PATCH (3.0.0 to 3.0.1): it defines a term the text already used
and matches the existing reading in the plan.[^constitution-v3-0-1] [^plan-constitution-check]

### Consequences

* Good, because the UI and the CLI need no telemetry dependency or budget file; the CLI removed its
  unused `libs/telemetry` dependency.[^cli-telemetry-removal]
* Good, because the sandbox runner needs no egress to a collector, so the sandbox network policy
  stays unchanged.[^research-r6]
* Neutral, because no metric counts output chunks per run; agent-runtime metrics are per activity,
  without a run ID.[^sandbox-activity]
* Good, because metrics carry no run ID, so the series count stays bounded.[^owner-decision-t170]
* Neutral, because metrics correlate to runs only by service, time window, and attributes, not per
  run.[^owner-decision-t170]
* Neutral, because per-run correlation is through traces and logs: spans and log records carry
  the run ID or the trace ID of a run trace.[^owner-decision-t170]
* Neutral, because metric data points carry no exemplars. opentelemetry_sdk 0.33.1 defines the
  exemplar type, but each aggregator exports an empty exemplar list and the SDK has no exemplar
  filter or reservoir.[^otel-sdk-0-33-1]

### Confirmation

The telemetry check fails if a metric data point carries a run ID.[^telemetry-check]

## Pros and Cons of the Options

### Keep "component" undefined and record the client exception in the plan's Complexity Tracking

* Bad, because the constitution text would still contradict FR-016. Rejected.

### OpenTelemetry inside the sandbox runner

* Bad, because it needs an egress path from the sandbox to the collector. Rejected for
  now.[^research-r6]

## More Information

### When to revisit

* A client gets server-side behaviour that runs unattended (e.g. a CLI daemon).
* A per-run metric for runner output is needed for budgets or incident diagnosis.
* An opentelemetry_sdk release records exemplars (exemplar filter and reservoir). Then metric data
  points can carry the trace ID of the run span, with no run ID attribute.[^otel-sdk-0-33-1]

[^constitution-v3-0-1]: Constitution v3.0.1: principles V to IX, Conventions defines component (service or sandbox runner)
[^spec-fr-016]: spec.md FR-011 and FR-016: sandbox denies egress; runner telemetry through agent-runtime
[^plan-constitution-check]: plan.md Constitution Check rows VII and IX: runner exports nothing, clients emit no telemetry
[^cli-telemetry-removal]: Commit f0c4cbe (T127, T128): CLI drops its libs/telemetry dependency
[^research-r6]: research.md R6 Sandbox: network policy allows egress only to the credential broker
[^sandbox-activity]: agent-runtime activities sandbox.rs and metrics.rs: runner step in the run span, per-activity metrics
[^service-yaml]: service.yaml of agent-runtime, control-api, credential-broker: budget files only for the three services
[^owner-decision-t170]: Owner decision 2026-12-10, T170: accept ADR-0018; metrics without run ID or exemplars
[^otel-sdk-0-33-1]: opentelemetry_sdk 0.33.1 src/metrics (internal/*.rs, data/mod.rs): aggregators export empty exemplar lists
[^telemetry-check]: tools/e2e telemetry_check.sh and telemetry_parse.py rule 4: no run ID on a metric data point
[^adr-log]: Bundle log 2026-12-09 and 2026-12-10: ADR-0018 added as draft, accepted in T170
