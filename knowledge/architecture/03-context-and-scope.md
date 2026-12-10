---
type: Architecture Section
title: "3. Context and Scope"
description: "arc42 section 3: delimits the system from its communication partners and specifies its external interfaces."
tags: [arc42, architecture, arc42-section-03]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:30:22Z" }
sources:
  - id: spec
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/spec.md
    title: "spec.md user stories and FR-017: user inputs and outputs, one user without sign-in"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: control-api-contract
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/control-api/api/v1/main.tsp#L60-L143"
    title: "control-api main.tsp /v1/runs: start, list, get, output, events (SSE), stop"
    last_modified: "2026-12-10T01:45:43+02:00"
  - id: proxy-code
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/credential-broker/internal/proxy/mod.rs#L1-L18"
    title: "proxy mod.rs header: credential in x-api-key or Bearer, streamed, no redirects"
    last_modified: "2026-12-09T16:02:51+02:00"
  - id: credential-secret-script
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/credential-broker/deploy/create-credential-secret.sh
    title: "create-credential-secret.sh: operator creates Secret credential-broker-credential by script"
    last_modified: "2026-12-09T01:13:05+02:00"
  - id: adr-0013
    resource: "/architecture/decisions/adr-0013-telemetry-export-and-collector.md"
    title: "ADR-0013: OTLP/HTTP export to the OpenTelemetry Collector in platform, debug exporter"
---

This section draws the boundary of the Temporal Agent Framework and lists all its external
interfaces.
The system in scope is everything in this repository that runs: the UI, the CLI, the three
services, and the sandbox runner. The [Building Block View](05-building-block-view.md) opens this black box.

## Business Context

C4 System Context diagram.

```mermaid
flowchart LR
  user["<b>User</b><br/>[Person]<br/>Starts, follows, lists,<br/>and stops agent runs"]:::person
  operator["<b>Operator</b><br/>[Person]<br/>Delegates the model credential;<br/>configures each environment"]:::person
  sys["<b>Temporal Agent Framework</b><br/>[Software System]<br/>Runs Claude agents as durable<br/>Temporal workflows, one Kata<br/>microVM sandbox per run"]:::system
  model["<b>Model provider</b><br/>[Software System, external: Claude API]<br/>Answers model requests"]:::external

  user -- "Sends prompt, stop, list, open<br/>[HTTP JSON, via UI or CLI]" --> sys
  sys -- "Streams live answer, run state, run list<br/>[SSE, HTTP JSON]" --> user
  operator -- "Delegates the credential, sets configuration<br/>[kubectl scripts]" --> sys
  sys -- "Provides logs, metrics, traces without secrets<br/>[OpenTelemetry Collector, debug exporter]" --> operator
  sys -- "Sends model requests with the credential;<br/>receives the streamed answer<br/>[HTTPS 443]" --> model

  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef system fill:#1168bd,stroke:#0b4884,color:#ffffff
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    lp["Person"]:::person
    ls["Software system in scope"]:::system
    le["External software system<br/>(not built by the project)"]:::external
    la["A"] -- "Relationship: label [technology]" --> lb["B"]
    lp ~~~ ls ~~~ le ~~~ la
  end
  classDef person fill:#08427b,stroke:#052e56,color:#ffffff
  classDef system fill:#1168bd,stroke:#0b4884,color:#ffffff
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  classDef plain fill:none,stroke:#888888
  class la,lb plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

Each arrow shows one direction of a relationship.

| Communication partner | Input to the framework | Output from the framework |
| --- | --- | --- |
| User | Prompt; stop; list and open runs | Answer text while the model produces it; run state; run list; readable failure reason[^spec] |
| Operator | The delegated credential (as a Kubernetes Secret); configuration per environment | Logs, metrics, and traces of the runs, without secrets[^credential-secret-script][^adr-0013] |
| Model provider (Claude API) | Streamed model answer | Model request, authenticated with the delegated credential[^proxy-code] |

* The tracer bullet serves one user without sign-in ([Introduction and Goals](01-introduction-and-goals.md)).
* The operator creates the credential Secret once per environment. The user does not delegate it through the UI yet.[^credential-secret-script]
* In dev and test, a mock model takes the place of the model provider. Prod uses `https://api.anthropic.com` ([Deployment View](07-deployment-view.md)).

**Technical neighbours.** Temporal, PostgreSQL, Kubernetes with Kata, and the OpenTelemetry
Collector are third-party platforms. The project deploys them; it does not build them. They
exchange no domain data with the outside, so they appear inside the system box: in the container
diagram of the [Building Block View](05-building-block-view.md) and in the
[Deployment View](07-deployment-view.md), not here.

## Technical Context

| Partner | Channel | Technical detail |
| --- | --- | --- |
| User (browser) | HTTP to the UI, then HTTP to the public API `/v1` | JSON and Server-Sent Events (SSE). No TLS in the tracer bullet ([Deployment View](07-deployment-view.md)).[^control-api-contract] |
| User (terminal) | HTTP from the CLI to the public API `/v1` | Same API as the UI. Text or JSON-lines output.[^control-api-contract] |
| Model provider | HTTPS (TCP 443) from credential-broker only | Public addresses only. The credential goes in `x-api-key` (API key) or `Authorization: Bearer` (subscription token). Redirects are not followed.[^proxy-code] |
| Operator | `kubectl` scripts; OTLP/HTTP (TCP 4318) to the collector | Secrets are created by script, never stored in git. The collector prints telemetry with a debug exporter.[^credential-secret-script][^adr-0013] |

**Access to the public API and the UI per environment** ([Deployment View](07-deployment-view.md)):

* dev: NodePort 30880 (API) and 30881 (UI) on k3s-apps (192.168.1.51). Policy `edge-lan-ingress` allows only `192.168.1.0/24`.
* test (undeployed since 2026-12-10): NodePort 30880 (API) and 30881 (UI), allowed only from `192.168.1.0/24`.
* prod (undeployed since 2026-12-10): Traefik routes `/v1` to control-api and all other paths to the UI. The middleware `lan-only` allows only `192.168.1.0/24`.
* The ingest API `/internal/v1` is not routed in any environment.

**Mapping of inputs and outputs to channels:**

| Domain input or output | Channel |
| --- | --- |
| Prompt, stop, list, open | `POST /v1/runs`, `POST /v1/runs/{id}/stop`, `GET /v1/runs`, `GET /v1/runs/{id}`[^control-api-contract] |
| Live answer and run state | `GET /v1/runs/{id}/events` (SSE) and `GET /v1/runs/{id}/output`[^control-api-contract] |
| Model request and answer | HTTPS from credential-broker to the provider; streamed, not buffered[^proxy-code] |
| Delegated credential | Kubernetes Secret `credential-broker-credential`, read only by credential-broker[^credential-secret-script] |
| Telemetry | OTLP/HTTP to the collector in namespace `platform`[^adr-0013] |

[^spec]: spec.md user stories and FR-017: user inputs and outputs, one user without sign-in
[^control-api-contract]: control-api main.tsp /v1/runs: start, list, get, output, events (SSE), stop
[^proxy-code]: proxy mod.rs header: credential in x-api-key or Bearer, streamed, no redirects
[^credential-secret-script]: create-credential-secret.sh: operator creates Secret credential-broker-credential by script
[^adr-0013]: ADR-0013: OTLP/HTTP export to the OpenTelemetry Collector in platform, debug exporter
