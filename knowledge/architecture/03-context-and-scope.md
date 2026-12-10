---
type: Architecture Section
title: "3. Context and Scope"
description: "arc42 section 3: delimits the system from its communication partners and specifies its external interfaces."
tags: [arc42, architecture, arc42-section-03]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
sources:
  - id: arc42-section-3
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/03_context_and_scope.adoc
    title: "arc42 template (EN), section 3: Context and Scope"
  - id: spec
    resource: "repository file specs/001-tracer-bullet/spec.md at commit 35623a2 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (001-tracer-bullet)"
  - id: control-api-contract
    resource: "repository file services/control-api/api/v1/main.tsp at commit 35623a2 (outside the bundle)"
    title: "Public API contract of control-api (TypeSpec)"
  - id: proxy-code
    resource: "repository file services/credential-broker/internal/proxy/mod.rs at commit 35623a2 (outside the bundle)"
    title: "credential-broker model proxy module header"
  - id: broker-overlays
    resource: "repository files services/credential-broker/deploy/overlays/{dev,test,prod}/kustomization.yaml at commit 35623a2 (outside the bundle)"
    title: "credential-broker overlays (credential kind, upstream URL)"
  - id: credential-secret-script
    resource: "repository file services/credential-broker/deploy/create-credential-secret.sh at commit 35623a2 (outside the bundle)"
    title: "Script that creates the credential Secret"
  - id: network-policies
    resource: "repository file deploy/environments/base/network/network-policies.yaml at commit 35623a2 (outside the bundle)"
    title: "Base network policies (namespaces, ports, egress)"
  - id: access-rules
    resource: "repository files deploy/environments/{dev,test,prod}/network/access.yaml at commit 35623a2 (outside the bundle)"
    title: "Access rules for control-api and ui per environment"
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
---

This section draws the boundary of the Temporal Agent Framework and lists all its external
interfaces.[^arc42-section-3]
The system in scope is everything in this repository that runs: the UI, the CLI, the three
services, and the sandbox runner. The [Building Block View](05-building-block-view.md) opens this black box.

## Business Context

```mermaid
flowchart LR
  user([User])
  operator([Operator])
  model[Model provider<br/>Claude API]
  sys[[Temporal Agent Framework]]
  user -- "prompt, stop, list, open" --> sys
  sys -- "live answer, run state, run list" --> user
  operator -- "delegated credential, configuration" --> sys
  sys -- "logs, metrics, traces" --> operator
  sys -- "model request with the credential" --> model
  model -- "streamed answer" --> sys
```

| Communication partner | Input to the framework | Output from the framework |
| --- | --- | --- |
| User | Prompt; stop; list and open runs | Answer text while the model produces it; run state; run list; readable failure reason[^spec] |
| Operator | The delegated credential (as a Kubernetes Secret); configuration per environment | Logs, metrics, and traces of the runs, without secrets[^credential-secret-script][^adr-0013] |
| Model provider (Claude API) | Streamed model answer | Model request, authenticated with the delegated credential[^proxy-code] |

* The tracer bullet serves one user without sign-in.[^spec]
* The operator creates the credential Secret once per environment. The user does not delegate it through the UI yet.[^credential-secret-script]
* In dev and test, a mock model takes the place of the model provider. Prod uses `https://api.anthropic.com`.[^broker-overlays]

**Technical neighbours.** Temporal, PostgreSQL, Kubernetes with Kata, and the OpenTelemetry
Collector are third-party platforms. The project deploys them; it does not build them. They
exchange no domain data with the outside, so they appear in the
[Deployment View](07-deployment-view.md), not here.

## Technical Context

| Partner | Channel | Technical detail |
| --- | --- | --- |
| User (browser) | HTTP to the UI, then HTTP to the public API `/v1` | JSON and Server-Sent Events (SSE). No TLS in the tracer bullet.[^control-api-contract][^access-rules] |
| User (terminal) | HTTP from the CLI to the public API `/v1` | Same API as the UI. Text or JSON-lines output.[^control-api-contract] |
| Model provider | HTTPS (TCP 443) from credential-broker only | Public addresses only. The credential goes in `x-api-key` (API key) or `Authorization: Bearer` (subscription token). Redirects are not followed.[^proxy-code][^network-policies] |
| Operator | `kubectl` scripts; OTLP/HTTP (TCP 4318) to the collector | Secrets are created by script, never stored in git. The collector prints telemetry with a debug exporter.[^credential-secret-script][^adr-0013] |

**Access to the public API and the UI per environment:**[^access-rules]

* dev: `kubectl port-forward` bound to `127.0.0.1`. No ingress.
* test: NodePort 30880 (API) and 30881 (UI), allowed only from `192.168.1.0/24`.
* prod: Traefik routes `/v1` to control-api and all other paths to the UI. The middleware `lan-only` allows only `192.168.1.0/24`.
* The ingest API `/internal/v1` is not routed in any environment.

**Mapping of inputs and outputs to channels:**

| Domain input or output | Channel |
| --- | --- |
| Prompt, stop, list, open | `POST /v1/runs`, `POST /v1/runs/{id}/stop`, `GET /v1/runs`, `GET /v1/runs/{id}`[^control-api-contract] |
| Live answer and run state | `GET /v1/runs/{id}/events` (SSE) and `GET /v1/runs/{id}/output`[^control-api-contract] |
| Model request and answer | HTTPS from credential-broker to the provider; streamed, not buffered[^proxy-code] |
| Delegated credential | Kubernetes Secret `credential-broker-credential`, read only by credential-broker[^credential-secret-script] |
| Telemetry | OTLP/HTTP to the collector in namespace `platform`[^adr-0013] |

[^arc42-section-3]: arc42 template (EN), section 3: Context and Scope
[^spec]: Feature specification: Tracer Bullet (001-tracer-bullet)
[^control-api-contract]: Public API contract of control-api (TypeSpec)
[^proxy-code]: credential-broker model proxy module header
[^broker-overlays]: credential-broker overlays (credential kind, upstream URL)
[^credential-secret-script]: Script that creates the credential Secret
[^network-policies]: Base network policies (namespaces, ports, egress)
[^access-rules]: Access rules for control-api and ui per environment
[^adr-0013]: ADR-0013: Telemetry export and OpenTelemetry Collector
