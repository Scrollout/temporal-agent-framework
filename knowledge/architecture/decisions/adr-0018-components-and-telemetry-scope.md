---
type: Architecture Decision
title: "ADR-0018: Components and the scope of telemetry"
description: "A component is a deployable framework service or the sandbox runner; the UI and the CLI are not components, and the sandbox runner meets the telemetry rule through agent-runtime, not by its own export."
tags: [adr, constitution, telemetry, observability, budgets, metrics]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T12:00:00Z" }
sources:
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: spec-fr-016
    resource: "repository file specs/001-tracer-bullet/spec.md, FR-011 and FR-016, at commit 1efef05 (outside the bundle)"
    title: "Spec 001-tracer-bullet: FR-011 and FR-016"
  - id: plan-constitution-check
    resource: "repository file specs/001-tracer-bullet/plan.md, Constitution Check rows VII and IX, at commit 1efef05 (outside the bundle)"
    title: "Plan 001-tracer-bullet: Constitution Check"
  - id: research-r6
    resource: "repository file specs/001-tracer-bullet/research.md, R6, at commit 1efef05 (outside the bundle)"
    title: "Research R6: Sandbox"
  - id: sandbox-activity
    resource: "repository files services/agent-runtime/internal/activities/sandbox.rs and metrics.rs at commit 1efef05 (outside the bundle)"
    title: "agent-runtime sandbox activity and activity metrics"
  - id: service-yaml
    resource: "repository files services/{agent-runtime,control-api,credential-broker}/service.yaml at commit 1efef05 (outside the bundle)"
    title: "Service budget files"
  - id: owner-decision-t170
    resource: "decision stated by the project owner on 2026-12-10 for task T170 in specs/001-tracer-bullet/tasks.md: option (a), accept this ADR without exemplars (not stored in the repository)"
    title: "Owner decision T170 (session notes)"
  - id: otel-sdk-0-33-1
    resource: "crate opentelemetry_sdk 0.33.1, src/metrics/internal/*.rs and src/metrics/data/mod.rs (crates.io, latest release on 2026-12-10)"
    title: "opentelemetry_sdk 0.33.1 metrics source"
  - id: telemetry-check
    resource: "repository files tools/e2e/telemetry_check.sh and tools/e2e/telemetry_parse.py, rule 4 (outside the bundle)"
    title: "Telemetry check, metric rule"
---

The constitution uses "each component" in two rules: CPU and memory budgets (Principle VI) and
telemetry (Principle VII). Version 3.0.1 defines the term. This decision records the definition
and how the sandbox runner meets the telemetry rule.

## Context

* Principles VI and VII say "Each component MUST" have budgets and emit structured logs, metrics,
  and traces. Version 3.0.0 did not define "component".[^constitution-v3-0-1]
* The repository also calls the UI and the CLI components (one Taskfile and CI job each). Read
  literally, the rules then required telemetry and budgets from the clients.[^plan-constitution-check]
* Budget files exist only for the three services.[^service-yaml]
* The sandbox runner is TypeScript and cannot use the Rust `libs/telemetry`. The sandbox network
  policy allows egress only to the credential broker.[^research-r6]

## Decision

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

The project owner accepted this decision on 2026-12-10 (task T170). Metrics stay without a run ID;
they correlate to runs through traces and logs, not through exemplars.[^owner-decision-t170]

The constitution amendment is a PATCH (3.0.0 to 3.0.1): it defines a term the text already used
and matches the existing reading in the plan.[^constitution-v3-0-1] [^plan-constitution-check]

## Consequences

* The UI and the CLI need no telemetry dependency or budget file; the CLI removed its unused
  `libs/telemetry` dependency.[^plan-constitution-check]
* The sandbox runner needs no egress to a collector, so the sandbox network policy stays
  unchanged.[^research-r6]
* No metric counts output chunks per run; agent-runtime metrics are per activity, without a run
  ID.[^sandbox-activity]
* Metrics carry no run ID, so the series count stays bounded. Metrics correlate to runs only by
  service, time window, and attributes, not per run.[^owner-decision-t170]
* Per-run correlation is through traces and logs: spans and log records carry the run ID or the
  trace ID of a run trace.[^owner-decision-t170]
* The telemetry check fails if a metric data point carries a run ID.[^telemetry-check]
* Metric data points carry no exemplars. opentelemetry_sdk 0.33.1 defines the exemplar type, but
  each aggregator exports an empty exemplar list and the SDK has no exemplar filter or
  reservoir.[^otel-sdk-0-33-1]

## Alternatives

* Keep "component" undefined and record the client exception in the plan's Complexity Tracking:
  rejected, because the constitution text would still contradict FR-016.
* OpenTelemetry inside the sandbox runner: rejected for now, because it needs an egress path from
  the sandbox to the collector.[^research-r6]

## When to revisit

* A client gets server-side behaviour that runs unattended (e.g. a CLI daemon).
* A per-run metric for runner output is needed for budgets or incident diagnosis.
* An opentelemetry_sdk release records exemplars (exemplar filter and reservoir). Then metric data
  points can carry the trace ID of the run span, with no run ID attribute.[^otel-sdk-0-33-1]

[^constitution-v3-0-1]: Project constitution v3.0.1
[^spec-fr-016]: Spec 001-tracer-bullet: FR-011 and FR-016
[^plan-constitution-check]: Plan 001-tracer-bullet: Constitution Check
[^research-r6]: Research R6: Sandbox
[^sandbox-activity]: agent-runtime sandbox activity and activity metrics
[^service-yaml]: Service budget files
[^owner-decision-t170]: Owner decision T170 (session notes)
[^otel-sdk-0-33-1]: opentelemetry_sdk 0.33.1 metrics source
[^telemetry-check]: Telemetry check, metric rule
