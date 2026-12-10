---
type: Architecture Section
title: "7. Deployment View"
description: "arc42 section 7: the technical infrastructure that executes the system and the mapping of building blocks onto it."
tags: [arc42, architecture, arc42-section-07]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T00:30:00Z" }
sources:
  - id: plan
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1b3c9d599ba98b8aadc6bb06147264a59d74d67b/specs/001-tracer-bullet/plan.md
    title: "plan.md Technical Context, Complexity Tracking: k3s and Kata in all environments, one 8-CPU node, test uses the mock model and a random credential (T191 option b)"
    last_modified: "2026-12-10T17:14:44+02:00"
  - id: postgres-base
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/642b817a150c48c3475000884631ff1e8fd4d009/deploy/environments/base/postgres.yaml#L19-L26"
    title: "postgres.yaml init script: databases temporal, temporal_visibility, control_api, credential_broker"
  - id: otel-values
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/642b817a150c48c3475000884631ff1e8fd4d009/deploy/environments/base/otel-collector-values.yaml#L41-L48"
    title: "otel-collector-values.yaml: OTLP/HTTP 4318, pipeline exporter debug, no backend"
  - id: adr-0012
    resource: /architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md
    title: "ADR-0012: test on k3s-ci, prod on k3s-apps; Kata install with kata-deploy 4.4.0 on both clusters"
  - id: dev-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/dev/README.md
    title: "dev README: ArgoCD on k3s-apps, 5 GiB PVC, 4 shards, reference result of CI run 48619654862"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: test-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/test/README.md
    title: "test README: undeployed 2026-12-10, platform choices, Services steps, last record CI run 48578016966"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: prod-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/prod/README.md
    title: "prod README: undeployed 2026-12-10, 20 GiB PVC, 128 shards, 168h retention, services never applied"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: check-pins
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/deploy/environments/base/check-pins.sh#L9-L16
    title: "check-pins.sh: test and prod chart versions must equal the dev pins"
    last_modified: "2026-12-09T04:17:41+02:00"
  - id: network-policies
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1b3c9d599ba98b8aadc6bb06147264a59d74d67b/deploy/environments/base/network/network-policies.yaml
    title: "network-policies.yaml: default-deny namespaces, allowed paths and ports, sandbox pod label"
    last_modified: "2026-12-10T17:14:44+02:00"
  - id: access-rules
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/deploy/environments
    title: "deploy/environments: {dev,test,prod}/network/access.yaml, dev/versions.env, base/kustomization.yaml, {test,prod}/argocd-application.yaml: NodePorts, prod Traefik lan-only, no TLS, chart pins, retention 72h, PostgreSQL 16.6"
    last_modified: "2026-12-09T04:17:41+02:00"
  - id: overlays
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/642b817a150c48c3475000884631ff1e8fd4d009
    title: "services/*/deploy and apps/ui/deploy: broker upstream and credential kind, Kata class, migrate Jobs, hashed ConfigMaps"
    last_modified: "2026-12-10T22:59:52+02:00"
  - id: argocd-services
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/6193d752d002cae858b7305ae3771bb2b25ab3ab/deploy/environments/test/argocd-services.yaml#L1-L2
    title: "test argocd-services.yaml: one Application per deployable plus agents-test"
    last_modified: "2026-12-10T10:55:59+02:00"
  - id: argocd-services-prod
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/33f1dcc79590f7c49393486b2153da033ce7bd01/deploy/environments/prod/argocd-services.yaml#L1-L2
    title: "prod argocd-services.yaml: -prod Applications plus agents-prod, no mock model"
    last_modified: "2026-12-10T16:40:22+02:00"
  - id: promote
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/33f1dcc79590f7c49393486b2153da033ce7bd01/tools/promote.sh#L1-L11
    title: "promote.sh header: dev and test from a CI run; prod copies test digests after evals-gate-test"
    last_modified: "2026-12-10T16:40:22+02:00"
  - id: promote-test
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/33f1dcc79590f7c49393486b2153da033ce7bd01
    title: "tools/checks/test-promote.sh and Taskfile.yml task promote: offline test of the prod gating"
    last_modified: "2026-12-10T16:40:22+02:00"
  - id: ci
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/f604e74f1ac0395db15ee6ce8278b5c9d64f1b94/.github/workflows/ci.yml
    title: "ci.yml: concurrency, pin-only skip, config-rollout job, image-digests artifact"
    last_modified: "2026-12-11T01:52:03+02:00"
  - id: config-rollout
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/03e72554c4b936fbdcff1efc58c2818416b1267d
    title: "tools/checks/config-rollout.py and Taskfile.yml task config-rollout: each pod uses a hashed ConfigMap"
    last_modified: "2026-12-10T15:17:18+02:00"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019 decision: dev on k3s-apps through ArgoCD; test and prod undeployed"
  - id: dev-argocd
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/9bb01e53909c27223441ea39f08a64405599087a/deploy/environments/dev
    title: "dev argocd-application.yaml, argocd-services.yaml, network/edge.yaml: NodePorts 30880/30881, edge-lan-ingress"
    last_modified: "2026-12-10T21:19:05+02:00"
---

This section shows the infrastructure that runs the framework in dev, test, and prod, and maps
each building block to it.
The building blocks are those of the [Building Block View](05-building-block-view.md).

## Infrastructure Level 1

Since 2026-12-10 only dev is deployed: on k3s-apps, through ArgoCD. test and prod are undeployed;
their files stay in the repository for a redeploy ([ADR-0019](decisions/adr-0019-dev-on-k3s-apps-via-argocd.md)).[^adr-0019]
The table below shows the planned mapping; the status table further down shows what runs.

C4 Deployment diagram of dev, the only deployed environment.
Ports and policies come from the base NetworkPolicies and the dev network overlay.[^network-policies][^dev-argocd]
test (k3s-ci) and prod (k3s-apps) use the same namespaces and workloads when redeployed; prod has no
mock model. The table below lists the other differences.

```mermaid
flowchart LR
  github["<b>GitHub</b><br/>[Software System, external]<br/>Git repository with the overlays;<br/>images in ghcr.io/scrollout"]:::external

  subgraph lan["Internal network 192.168.1.0/24 [Deployment Node: LAN]"]
    subgraph host["User or developer computer [Deployment Node]"]
      browser["<b>Web browser</b><br/>[Deployment Node]<br/>Runs the UI files"]:::node
      cli["<b>CLI</b><br/>[Container instance: Rust binary]"]:::container
    end
    subgraph kapps["k3s-apps 192.168.1.51 [Deployment Node: Hyper-V VM, k3s, 8 CPU, about 15 GiB]"]
      edges["<b>NodePorts 30880, 30881</b><br/>[Infrastructure Node: Services control-api-edge, ui-edge]<br/>Policy edge-lan-ingress: 192.168.1.0/24 only"]:::infra
      kapi["<b>Kubernetes API server</b><br/>[Infrastructure Node: k3s, 6443]"]:::infra
      argo["<b>ArgoCD</b><br/>[Infrastructure Node: namespace argocd]<br/>Syncs the dev Applications"]:::infra
      subgraph nsagents["Namespace agents [Deployment Node: default-deny]"]
        ui["<b>ui</b><br/>[Container instance: nginx, 8080]"]:::container
        capi["<b>control-api</b><br/>[Container instance: Rust, 8080 public, 8081 ingest]<br/>Job control-api-migrate (PreSync)"]:::container
        art["<b>agent-runtime</b><br/>[Container instance: Rust, no ingress]"]:::container
        broker["<b>credential-broker</b><br/>[Container instance: Rust, 8080 proxy, 8081 token API]<br/>Job credential-broker-migrate (PreSync)"]:::container
        mock["<b>mock-model</b><br/>[Container instance: Node 24, 8089]<br/>Test double of the model provider;<br/>dev and test only"]:::container
      end
      subgraph nssandbox["Namespace agents-sandbox [Deployment Node: default-deny]"]
        subgraph kata["Pod run-&lt;runId&gt; [Deployment Node: Kata microVM, kata-qemu-runtime-rs]"]
          runner["<b>sandbox runner</b><br/>[Container instance: TypeScript, Node 24]<br/>One pod per run"]:::container
        end
      end
      subgraph nsplatform["Namespace platform [Deployment Node: default-deny]"]
        pg[("<b>PostgreSQL 16.6</b><br/>[Container instance: StatefulSet, PVC 5 GiB]")]:::thirdparty
        temporal["<b>Temporal Server 1.32.3</b><br/>[Container instance: Helm chart 1.9.0]<br/>4 history shards, retention 72h"]:::thirdparty
        otel["<b>OpenTelemetry Collector</b><br/>[Container instance: Helm chart 0.184.3]<br/>OTLP/HTTP 4318, debug exporter"]:::thirdparty
      end
    end
  end

  browser -- "Loads the UI<br/>[HTTP, 30881]" --> edges
  browser -- "Calls /v1 (CORS)<br/>[HTTP JSON, SSE, 30880]" --> edges
  cli -- "Calls /v1<br/>[HTTP JSON, SSE, 30880]" --> edges
  edges -- "Forwards<br/>[TCP 8080]" --> ui
  edges -- "Forwards<br/>[TCP 8080]" --> capi
  argo -- "Pulls the overlays<br/>[git]" --> github
  argo -- "Applies the manifests" --> kapi
  kapps -. "Pulls the images<br/>[HTTPS, Secret ghcr-pull]" .-> github
  capi -- "SQL [5432]" --> pg
  capi -- "Starts, signals<br/>[gRPC 7233]" --> temporal
  art -- "Polls tasks<br/>[gRPC 7233]" --> temporal
  art -- "Forwards chunks, state<br/>[HTTP 8081]" --> capi
  art -- "Issues, revokes run tokens<br/>[HTTP 8081]" --> broker
  art -- "Creates pod and Secret;<br/>follows log [HTTPS 6443]" --> kapi
  kapi -. "Starts" .-> runner
  runner -- "Model requests<br/>[HTTP 8080]" --> broker
  broker -- "SQL [5432]" --> pg
  broker -- "Forwards model requests<br/>[HTTP 8089]" --> mock
  temporal -- "SQL [5432]" --> pg
  capi & art & broker -- "Telemetry<br/>[OTLP/HTTP 4318]" --> otel

  classDef node fill:none,stroke:#888888
  classDef infra fill:#e6e6e6,stroke:#6b6b6b,color:#000000
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  style lan fill:none,stroke:#888888
  style host fill:none,stroke:#888888
  style kapps fill:none,stroke:#888888
  style nsagents fill:none,stroke:#888888
  style nssandbox fill:none,stroke:#888888
  style kata fill:none,stroke:#888888
  style nsplatform fill:none,stroke:#888888
```

```mermaid
flowchart LR
  subgraph legend["Legend"]
    ln["Deployment node"]:::node
    li["Infrastructure node"]:::infra
    lc["Container instance built by the project"]:::container
    lt["Third-party container instance"]:::thirdparty
    le["External software system"]:::external
    la["A"] -- "Call [protocol, port]" --> lb["B"]
    lx["A"] -. "Done by the platform" .-> ly["B"]
    ln ~~~ li ~~~ lc ~~~ lt ~~~ le ~~~ la ~~~ lx
  end
  classDef node fill:none,stroke:#888888
  classDef infra fill:#e6e6e6,stroke:#6b6b6b,color:#000000
  classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
  classDef thirdparty fill:none,stroke:#438dd5,stroke-dasharray:4 4
  classDef external fill:#999999,stroke:#6b6b6b,color:#ffffff
  classDef plain fill:none,stroke:#888888
  class la,lb,lx,ly plain
  style legend fill:none,stroke:#888888,stroke-dasharray:2 2
```

In prod, credential-broker calls the model provider over HTTPS 443 instead of the mock model, and
Traefik with allowlist `lan-only` replaces the NodePorts.[^overlays][^access-rules]

| Element | dev | test | prod |
| --- | --- | --- | --- |
| Node | Cluster `k3s-apps` (Hyper-V VM), namespaces shared with prod; one of the two runs at a time[^adr-0019] | Cluster `k3s-ci` (Hyper-V VM)[^adr-0012] | Cluster `k3s-apps` (Hyper-V VM)[^adr-0012] |
| Node size | One node, 8 CPU, about 15 GiB, shared with ArgoCD[^plan][^dev-readme] | One node, 8 CPU, about 15 GiB[^plan] | One node, 8 CPU, about 15 GiB[^plan] |
| Deployment | `tools/promote.sh dev <ci-run-id>`, commit and push; ArgoCD on k3s-apps syncs[^dev-readme] | `tools/promote.sh test <ci-run-id>`, commit and push; ArgoCD on k3s-apps syncs[^test-readme] | `tools/promote.sh prod` copies the test digests after a passed `evals-test` gate, commit and push; ArgoCD on k3s-apps syncs[^promote][^prod-readme] |
| Sandbox runtime | Kata, runtime class `kata-qemu-runtime-rs` (kata-deploy 4.4.0)[^adr-0012][^overlays] | Same[^overlays] | Same[^overlays] |
| Model upstream of the broker | Mock model[^overlays] | Mock model[^overlays] | `https://api.anthropic.com`[^overlays] |
| Credential | Developer's own subscription token[^overlays] | Random value of kind `api_key`, not an Anthropic API key: the upstream is the mock model.[^overlays][^test-readme] This deviates from the [constitution](02-architecture-constraints.md) (an API key per environment).[^plan] | Anthropic API key (prod) |
| Access to UI and API | NodePort 30880 (control-api) and 30881 (UI) on 192.168.1.51 from the internal network; no Traefik route. The UI calls the control-api edge (CORS).[^dev-argocd][^dev-readme] | NodePort 30880 (control-api) and 30881 (UI) from the internal network. The UI calls the control-api edge; control-api allows the UI origin (CORS).[^access-rules][^test-readme] | Traefik with allowlist `lan-only`. One origin: `/v1` goes to control-api, all other paths to the UI, so no CORS.[^access-rules][^test-readme] |

**Motivation.**

* Exactly three environments. Credentials, execution history, and data do not cross them ([Architecture Constraints](02-architecture-constraints.md)).
* The same distribution (k3s) and the same Kata runtime class in all three, so test shows prod behaviour.[^plan]
* dev runs on k3s-apps through ArgoCD, so it deploys the same way as test. It replaced a WSL2 distro on the developer machine.[^adr-0019]
* One node per environment fits the efficiency goal. One PostgreSQL server per environment hosts all databases ([Architecture Constraints](02-architecture-constraints.md)).

**Quality and performance features.**

* Network: default-deny in namespaces `platform`, `agents`, and `agents-sandbox`. Each allowed path is an explicit NetworkPolicy.[^network-policies]
* No public ingress and no TLS. The UI and the API are reachable only from the internal network.[^access-rules][^dev-argocd]
* One replica of each service.[^overlays]

**Mapping of building blocks to infrastructure.** The same mapping holds in each environment.

| Namespace | Workload | Building block |
| --- | --- | --- |
| `agents` | Deployments `control-api`, `agent-runtime`, `credential-broker`, `ui` (each on TCP 8080; control-api also serves `/internal/v1` on 8081 and credential-broker its token API on 8081; agent-runtime has no ingress) | control-api, agent-runtime, credential-broker, UI[^network-policies] |
| `agents` | Jobs `control-api-migrate` and `credential-broker-migrate` (mode `migrate`) | Schema migrations of control-api and credential-broker[^overlays] |
| `agents-sandbox` | One pod `run-<runId>` per run, label `sandbox="true"`, created by agent-runtime | sandbox runner[^network-policies] |
| `platform` | PostgreSQL, Temporal, OpenTelemetry Collector | Third-party neighbours[^network-policies] |
| Developer machine or any host | Binary `cli` | CLI |

**Status per environment (working tree of 2026-12-10).**

| Environment | Platform | Framework services |
| --- | --- | --- |
| dev | Running on k3s-apps: `postgres-dev`, `temporal-dev`, `otel-collector-dev`, `network-dev` Synced and Healthy (2026-12-10)[^dev-readme] | Running the images of CI run `48619654862` through ArgoCD. All Applications Synced and Healthy. All end-to-end scripts and UI browser tests passed on 2026-12-10.[^dev-readme] |
| test | Undeployed on 2026-12-10: Applications, namespaces, and PVC data deleted on k3s-ci[^test-readme] | Undeployed. The last record (2026-12-10) used the images of CI run `48578016966`.[^test-readme] |
| prod | Undeployed on 2026-12-10: Applications, namespaces, and PVC data deleted on k3s-apps[^prod-readme] | Never deployed. The Applications exist in the repository (`argocd-services.yaml`).[^argocd-services-prod] |

* CI builds each image once on a push to `main`. It pushes the image to `ghcr.io/scrollout/<name>` and publishes the artifact `image-digests`.[^ci]
* A push that changes only overlay image pins (a promotion commit) skips the build, test, and image jobs; the overlay checks still run. A newer run cancels the older run of the same ref, on `main` too; the next run then builds the images again (tasks T200, T201).[^ci]
* `tools/promote.sh <environment> <ci-run-id>` writes the CI digests into the overlays of dev or test. The commit is the record.[^promote]
* `tools/promote.sh prod` takes no CI run. It copies the digests of the test overlays into the prod overlays. It refuses unless the job `evals-gate-test` passed on a commit whose test overlays pin the same digests. It never copies the mock model.[^promote]
* `task promote` tests this gating offline with a fake `gh`; `task checks` runs it.[^promote-test]
* In dev and test, one ArgoCD Application per deployable syncs the overlays from the branch. `agents-test` adds the default ServiceAccounts with the pull Secret and the test-only mock model.[^argocd-services]
* In prod, the same Applications exist with the suffix `-prod`. `agents-prod` adds the default ServiceAccounts with the pull Secret, without the mock model.[^argocd-services-prod]
* The schema migrations run as ArgoCD PreSync hooks.[^test-readme]
* One-time Secrets per cluster, never in git: `ghcr-pull`, the ingest key, and the broker credential.[^test-readme]

## Infrastructure Level 2

### Namespace platform

| Element | dev | test | prod |
| --- | --- | --- | --- |
| PostgreSQL 16.6 StatefulSet, PVC `local-path` | 5 GiB[^dev-readme] | 10 GiB[^test-readme] | 20 GiB[^prod-readme] |
| Temporal (Helm chart 1.9.0, server 1.32.3); persistence and visibility on PostgreSQL | `numHistoryShards` 4[^dev-readme] | 128[^test-readme] | 128[^prod-readme] |
| Temporal namespace `default`, retention | 72h[^access-rules] | 72h[^test-readme] | 168h[^prod-readme] |
| OpenTelemetry Collector (chart 0.184.3), OTLP/HTTP 4318, `debug` exporter, no backend | Yes[^otel-values] | Yes[^test-readme] | Yes[^prod-readme] |

PostgreSQL databases: `temporal`, `temporal_visibility`, `control_api`, `credential_broker`.[^postgres-base]

### Version pins

* PostgreSQL: one pin in `deploy/environments/base/kustomization.yaml`.[^access-rules]
* Temporal and collector charts: `deploy/environments/dev/versions.env`. The test and prod ArgoCD Applications repeat them.[^access-rules]
* `check-pins.sh` checks offline that the chart versions in test and prod equal the dev pins.[^check-pins]
* Detail: [ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md).

### Allowed network paths

| From | To | Port |
| --- | --- | --- |
| control-api | PostgreSQL; Temporal frontend | 5432; 7233 |
| agent-runtime | Temporal frontend; control-api ingest and credential-broker token API; Kubernetes API server | 7233; 8081; 6443 |
| credential-broker | PostgreSQL; public addresses only (private ranges excluded) | 5432; 443 |
| Sandbox pod | credential-broker model proxy (not the token API); CoreDNS | 8080; 53 |
| control-api, agent-runtime, credential-broker | OpenTelemetry Collector | 4318 |

All paths come from the base NetworkPolicies.[^network-policies]

### Configuration per environment

One build artifact runs in each environment. Each difference comes from a configuration value,
not from a branch on the environment name ([Architecture Constraints](02-architecture-constraints.md)). The Kustomize overlays
(`deploy/overlays/{dev,test,prod}`) set only environment variables and image pins.[^overlays]

Each generated ConfigMap name ends with a content hash. A config-only change gives a new name, so
the pods roll after an ArgoCD sync.[^overlays] `task config-rollout` renders each overlay offline
and fails if a pod uses a ConfigMap without the hash. CI runs it.[^config-rollout][^ci]

[^plan]: plan.md Technical Context, Complexity Tracking: k3s and Kata in all environments, one 8-CPU node, test uses the mock model and a random credential (T191 option b)
[^dev-readme]: dev README: ArgoCD on k3s-apps, 5 GiB PVC, 4 shards, reference result of CI run 48619654862
[^postgres-base]: postgres.yaml init script: databases temporal, temporal_visibility, control_api, credential_broker
[^otel-values]: otel-collector-values.yaml: OTLP/HTTP 4318, pipeline exporter debug, no backend
[^adr-0012]: ADR-0012: test on k3s-ci, prod on k3s-apps; Kata install with kata-deploy 4.4.0 on both clusters
[^test-readme]: test README: undeployed 2026-12-10, platform choices, Services steps, last record CI run 48578016966
[^prod-readme]: prod README: undeployed 2026-12-10, 20 GiB PVC, 128 shards, 168h retention, services never applied
[^check-pins]: check-pins.sh: test and prod chart versions must equal the dev pins
[^network-policies]: network-policies.yaml: default-deny namespaces, allowed paths and ports, sandbox pod label
[^access-rules]: deploy/environments: {dev,test,prod}/network/access.yaml, dev/versions.env, base/kustomization.yaml, {test,prod}/argocd-application.yaml: NodePorts, prod Traefik lan-only, no TLS, chart pins, retention 72h, PostgreSQL 16.6
[^overlays]: services/*/deploy and apps/ui/deploy: broker upstream and credential kind, Kata class, migrate Jobs, hashed ConfigMaps
[^argocd-services]: test argocd-services.yaml: one Application per deployable plus agents-test
[^argocd-services-prod]: prod argocd-services.yaml: -prod Applications plus agents-prod, no mock model
[^promote]: promote.sh header: dev and test from a CI run; prod copies test digests after evals-gate-test
[^promote-test]: tools/checks/test-promote.sh and Taskfile.yml task promote: offline test of the prod gating
[^ci]: ci.yml: concurrency, pin-only skip, config-rollout job, image-digests artifact
[^config-rollout]: tools/checks/config-rollout.py and Taskfile.yml task config-rollout: each pod uses a hashed ConfigMap
[^adr-0019]: ADR-0019 decision: dev on k3s-apps through ArgoCD; test and prod undeployed
[^dev-argocd]: dev argocd-application.yaml, argocd-services.yaml, network/edge.yaml: NodePorts 30880/30881, edge-lan-ingress
