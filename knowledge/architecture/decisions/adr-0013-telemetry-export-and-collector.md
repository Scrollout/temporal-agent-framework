---
type: Architecture Decision
title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
description: "Services export redacted traces, logs, and metrics over OTLP/HTTP to a pinned OpenTelemetry Collector in namespace platform that prints them with a debug exporter; there is no telemetry backend yet."
tags: [adr, telemetry, opentelemetry, observability]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:45:53Z" }
sources:
  - id: research-r15
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/363ceea8d4584c11e92a39f41da3e7b3013d42ef/specs/001-tracer-bullet/research.md?plain=1#L311-L345"
    title: "research.md R15: collector with debug exporter, no backend; owner decision 2026-12-09"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L78-L79"
    title: "constitution v3.0.0 principle VII: emit logs, metrics, traces; no secrets in telemetry"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: telemetry-lib
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/bf2413767eabbe6cc40cef3c99935b9c9b2f0995/libs/telemetry"
    title: "libs/telemetry v0.2.0 (src/lib.rs, README.md): OTLP/HTTP export, redaction, telemetry::meter"
    last_modified: "2026-12-09T04:27:22+02:00"
  - id: collector-values
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/363ceea8d4584c11e92a39f41da3e7b3013d42ef/deploy/environments"
    title: "base/otel-collector-values.yaml, dev/versions.env, test and prod argocd-application.yaml: collector pins"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: network-policies
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/363ceea8d4584c11e92a39f41da3e7b3013d42ef/deploy/environments/base/network/network-policies.yaml"
    title: "network-policies.yaml: otel-collector-ingress and telemetry-egress on TCP 4318"
    last_modified: "2026-12-09T04:17:41+02:00"
  - id: service-metrics
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/363ceea8d4584c11e92a39f41da3e7b3013d42ef/services"
    title: "credential-broker proxy/mod.rs and agent-runtime activities/metrics.rs: metric names (T099)"
    last_modified: "2026-12-09T04:40:33+02:00"
  - id: otel-helm-collector
    resource: "https://opentelemetry.io/docs/platforms/kubernetes/helm/collector/"
    title: "OpenTelemetry Collector Helm chart: requires that mode is set"
  - id: jaeger-apis
    resource: "https://www.jaegertracing.io/docs/latest/architecture/apis/"
    title: "Jaeger APIs: only tracing data is accepted"
  - id: adr-0018
    resource: /architecture/decisions/adr-0018-components-and-telemetry-scope.md
    title: "ADR-0018: component definition; sandbox runner emits through agent-runtime"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev synced by ArgoCD on k3s-apps (Applications with suffix -dev)"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: accept ADR-0010 to ADR-0015 (not stored in the repository)"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: adr-log
    resource: /log.md
    title: "Bundle log: ADR-0013 proposed 2026-12-09, accepted 2026-12-11"
---

# Telemetry export and OpenTelemetry Collector

Services export redacted traces, logs, and metrics over OTLP/HTTP to a pinned OpenTelemetry
Collector in namespace `platform` that prints them with a debug exporter; there is no telemetry
backend yet.

**Status:** accepted · **Date:** 2026-12-11 (proposed 2026-12-09) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

Each component must emit structured logs, metrics, and traces, correlated across agents, and
telemetry must not contain secrets.[^constitution] A component is a deployable framework service or
the sandbox runner; the UI and the CLI are not components, and the sandbox runner meets the rule
through agent-runtime, not by its own export.[^adr-0018] The constitution and the spec require emission;
they name no backend, retention, or query UI.[^research-r15]

## Considered Options

* Collector with the debug exporter, no backend
* Collector with Jaeger v2
* Collector with Tempo, Loki, Prometheus, and Grafana
* `grafana/otel-lgtm`, SigNoz, or OpenObserve
* Export disabled

## Decision Outcome

Chosen option: "Collector with the debug exporter, no backend", because the constitution and the
spec require emission and name no backend, retention, or query UI.[^research-r15]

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

### Consequences

* Bad, because telemetry is visible only as collector output (`kubectl logs`); the canary search
  for secrets reads it there. Nothing is retained.[^research-r15]
* Bad, because incident diagnosis is weak without a store; the confidence of the decision is
  medium.[^research-r15]
* Neutral, because correlation to the run is through traces and logs, not metric
  attributes.[^service-metrics]
* Neutral, because collector CPU and memory are not documented in the sources read; the resource
  values are initial.[^research-r15]

## Pros and Cons of the Options

### Collector with Jaeger v2

* Neutral, because it is the runner-up when a trace UI is needed.[^research-r15]
* Bad, because Jaeger accepts "Only tracing data".[^jaeger-apis]

### Collector with Tempo, Loki, Prometheus, and Grafana

* Bad, because it needs four to five charts, heavy for dev.[^research-r15]

### `grafana/otel-lgtm`, SigNoz, or OpenObserve

* Bad, because each is dev-only by vendor statement, too heavy for dev, or needs a licence review
  (AGPL-3.0).[^research-r15]

### Export disabled

* Bad, because it fails the emission requirement.[^research-r15]

## More Information

The chart "requires that `mode` is set".[^otel-helm-collector]

### When to revisit

* A retention or search requirement: add a backend, Jaeger v2 first.[^research-r15]
* A store is needed for logs and metrics: the library now exports them, so the choice of a store
  for them is open.[^research-r15]
* Dashboards in test or prod, or a collector footprint above the resource budget.[^research-r15]

[^research-r15]: research.md R15: collector with debug exporter, no backend; owner decision 2026-12-09
[^constitution]: constitution v3.0.0 principle VII: emit logs, metrics, traces; no secrets in telemetry
[^telemetry-lib]: libs/telemetry v0.2.0 (src/lib.rs, README.md): OTLP/HTTP export, redaction, telemetry::meter
[^collector-values]: base/otel-collector-values.yaml, dev/versions.env, test and prod argocd-application.yaml: collector pins
[^network-policies]: network-policies.yaml: otel-collector-ingress and telemetry-egress on TCP 4318
[^service-metrics]: credential-broker proxy/mod.rs and agent-runtime activities/metrics.rs: metric names (T099)
[^otel-helm-collector]: OpenTelemetry Collector Helm chart: requires that mode is set
[^jaeger-apis]: Jaeger APIs: only tracing data is accepted
[^adr-0018]: ADR-0018: component definition; sandbox runner emits through agent-runtime
[^adr-0019]: ADR-0019: dev synced by ArgoCD on k3s-apps (Applications with suffix -dev)
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^adr-log]: Bundle log: ADR-0013 proposed 2026-12-09, accepted 2026-12-11
