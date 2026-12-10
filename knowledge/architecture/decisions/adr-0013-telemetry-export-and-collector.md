---
type: Architecture Decision
title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
description: "Services export redacted traces, logs, and metrics over OTLP/HTTP to a pinned OpenTelemetry Collector in namespace platform that prints them with a debug exporter; there is no telemetry backend yet."
tags: [adr, telemetry, opentelemetry, observability]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T19:44:07Z" }
sources:
  - id: research-r15
    resource: "repository file specs/001-tracer-bullet/research.md, R15, at commit 363ceea (outside the bundle)"
    title: "Research R15: Telemetry collector and backend"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: telemetry-lib
    resource: "repository directory libs/telemetry/ (src/lib.rs, README.md) at tag telemetry-v0.2.0, commit bf24137 (outside the bundle)"
    title: "libs/telemetry v0.2.0"
  - id: collector-values
    resource: "repository files deploy/environments/base/otel-collector-values.yaml, deploy/environments/dev/versions.env, and deploy/environments/{test,prod}/argocd-application.yaml at commit 363ceea (outside the bundle)"
    title: "OpenTelemetry Collector deployment files"
  - id: network-policies
    resource: "repository file deploy/environments/base/network/network-policies.yaml (otel-collector-ingress, telemetry-egress) at commit 363ceea (outside the bundle)"
    title: "Network policies for telemetry"
  - id: service-metrics
    resource: "repository files services/credential-broker/internal/proxy/mod.rs and services/agent-runtime/internal/activities/metrics.rs at commit 363ceea (outside the bundle)"
    title: "Service metrics (task T099)"
  - id: otel-helm-collector
    resource: "https://opentelemetry.io/docs/platforms/kubernetes/helm/collector/"
    title: "OpenTelemetry: Collector Helm chart (quoted in research R15)"
  - id: jaeger-apis
    resource: "https://www.jaegertracing.io/docs/latest/architecture/apis/"
    title: "Jaeger: APIs (quoted in research R15)"
  - id: adr-0018
    resource: /architecture/decisions/adr-0018-components-and-telemetry-scope.md
    title: "ADR-0018: Components and the scope of telemetry"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed"
---

Services export redacted traces, logs, and metrics over OTLP/HTTP to a pinned OpenTelemetry
Collector in namespace `platform` that prints them with a debug exporter; there is no telemetry
backend yet.

## Context

Each component must emit structured logs, metrics, and traces, correlated across agents, and
telemetry must not contain secrets.[^constitution] A component is a deployable framework service or
the sandbox runner; the UI and the CLI are not components, and the sandbox runner meets the rule
through agent-runtime, not by its own export.[^adr-0018] The constitution and the spec require emission;
they name no backend, retention, or query UI.[^research-r15]

## Decision

* `libs/telemetry` exports traces, logs, and metrics over OTLP/HTTP to `/v1/traces`, `/v1/logs`,
  and `/v1/metrics` of `TELEMETRY_OTLP_ENDPOINT`, since tag `telemetry-v0.2.0`.[^telemetry-lib]
* Redaction runs before export: span attributes, log bodies and attributes, and metric attributes
  pass the same rules. The library sets no global meter provider, so services get meters only
  through `telemetry::meter`, which redacts attributes.[^telemetry-lib]
* One OpenTelemetry Collector runs in namespace `platform`: official Helm chart
  `opentelemetry-collector` 0.184.3, core image `otel/opentelemetry-collector` 0.166.0 pinned by
  digest, `mode: deployment`, one replica, Service `otel-collector` on TCP 4318 (OTLP/HTTP
  only).[^collector-values]
* Traces, logs, and metrics pipelines go through `memory_limiter` and `batch` to the `debug`
  exporter with `verbosity: detailed`. No backend stores the data.[^collector-values]
* Each environment installs the collector with an ArgoCD Application: `otel-collector-dev`,
  `otel-collector-test`, and `otel-collector-prod`.[^collector-values][^adr-0019]
* Network policy `telemetry-egress` in `agents` lets control-api, agent-runtime, and
  credential-broker reach the collector on TCP 4318; `otel-collector-ingress` in `platform`
  accepts only that traffic.[^network-policies]
* Service metrics use bounded attributes and no run ID:[^service-metrics]
  * credential-broker: `credential_broker.requests` (counter) and
    `credential_broker.upstream.duration` (histogram, seconds), by audit `outcome`.
  * agent-runtime: `agent_runtime.activity.executions` (counter) and
    `agent_runtime.activity.duration` (histogram, seconds), by `activity` and `outcome`, emitted
    from activities only, never from workflow code.

The project owner approved the collector decision on 2026-12-09.[^research-r15]

## Consequences

* Telemetry is visible only as collector output (`kubectl logs`); the canary search for secrets
  reads it there. Nothing is retained.[^research-r15]
* Incident diagnosis is weak without a store; the confidence of the decision is medium.[^research-r15]
* Correlation to the run is through traces and logs, not metric attributes.[^service-metrics]
* Collector CPU and memory are not documented in the sources read; the resource values are
  initial.[^research-r15]

## Alternatives

* Collector with Jaeger v2: Jaeger accepts "Only tracing data";[^jaeger-apis] it is the runner-up
  when a trace UI is needed.[^research-r15]
* Collector with Tempo, Loki, Prometheus, and Grafana: four to five charts, heavy for dev.[^research-r15]
* `grafana/otel-lgtm`, SigNoz, OpenObserve: dev-only by vendor statement, too heavy for dev, or a
  licence review needed (AGPL-3.0).[^research-r15]
* Export disabled: fails the emission requirement.[^research-r15]

The chart "requires that `mode` is set".[^otel-helm-collector]

## When to revisit

* A retention or search requirement: add a backend, Jaeger v2 first.[^research-r15]
* A store is needed for logs and metrics: the library now exports them, so the choice of a store
  for them is open.[^research-r15]
* Dashboards in test or prod, or a collector footprint above the resource budget.[^research-r15]

[^research-r15]: Research R15: Telemetry collector and backend
[^constitution]: Project constitution v3.0.0
[^telemetry-lib]: libs/telemetry v0.2.0
[^collector-values]: OpenTelemetry Collector deployment files
[^network-policies]: Network policies for telemetry
[^service-metrics]: Service metrics (task T099)
[^otel-helm-collector]: OpenTelemetry: Collector Helm chart (quoted in research R15)
[^jaeger-apis]: Jaeger: APIs (quoted in research R15)
[^adr-0018]: ADR-0018: Components and the scope of telemetry
[^adr-0019]: ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed
