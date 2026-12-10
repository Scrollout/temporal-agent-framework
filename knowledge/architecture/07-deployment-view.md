---
type: Architecture Section
title: "7. Deployment View"
description: "arc42 section 7: the technical infrastructure that executes the system and the mapping of building blocks onto it."
tags: [arc42, architecture, arc42-section-07]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T17:34:32Z" }
sources:
  - id: arc42-section-7
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/07_deployment_view.adoc
    title: "arc42 template (EN), section 7: Deployment View"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: plan
    resource: "repository file specs/001-tracer-bullet/plan.md at commit 35623a2 (outside the bundle)"
    title: "Implementation plan: Tracer Bullet (Technical Context, Complexity Tracking)"
  - id: dev-readme
    resource: "repository file deploy/environments/dev/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Dev environment: k3s in WSL2, platform, services, end-to-end records"
  - id: test-readme
    resource: "repository file deploy/environments/test/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Test environment: platform, services, reference result, open items"
  - id: prod-readme
    resource: "repository file deploy/environments/prod/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Prod platform: install steps, status, and the services steps"
  - id: versions
    resource: "repository files deploy/environments/dev/versions.env and deploy/environments/base/kustomization.yaml at commit 35623a2 (outside the bundle)"
    title: "Version pins of the platform"
  - id: check-pins
    resource: "repository file deploy/environments/base/check-pins.sh at commit 35623a2 (outside the bundle)"
    title: "Offline check of the version pins"
  - id: network-policies
    resource: "repository file deploy/environments/base/network/network-policies.yaml at the Phase 31 commit (T188, T190: token API and ingest on port 8081) (outside the bundle)"
    title: "Base network policies (namespaces, ports, egress)"
  - id: access-rules
    resource: "repository files deploy/environments/{dev,test,prod}/network/access.yaml at commit 35623a2 (outside the bundle)"
    title: "Access rules for control-api and ui per environment"
  - id: overlays
    resource: "repository directories services/*/deploy/ and apps/ui/deploy/ at the working tree of 2026-12-10 (outside the bundle)"
    title: "Service deployment bases and overlays"
  - id: argocd-apps
    resource: "repository files deploy/environments/{test,prod}/argocd-application.yaml at commit 35623a2 (outside the bundle)"
    title: "ArgoCD Applications of the platform"
  - id: argocd-services
    resource: "repository file deploy/environments/test/argocd-services.yaml at commit 6193d75 (outside the bundle)"
    title: "ArgoCD Applications of the services in test"
  - id: argocd-services-prod
    resource: "repository file deploy/environments/prod/argocd-services.yaml at the working tree of 2026-12-10 (outside the bundle)"
    title: "ArgoCD Applications of the services in prod"
  - id: promote
    resource: "repository file tools/promote.sh at the working tree of 2026-12-10 (outside the bundle)"
    title: "Promotion of CI image digests into the overlays"
  - id: promote-test
    resource: "repository files tools/checks/test-promote.sh and Taskfile.yml (task promote) at the working tree of 2026-12-10 (outside the bundle)"
    title: "Offline test of the prod gating of tools/promote.sh"
  - id: ci
    resource: "repository file .github/workflows/ci.yml at the working tree of 2026-12-10 (outside the bundle)"
    title: "CI workflow (image job, config-rollout job)"
  - id: config-rollout
    resource: "repository files tools/checks/config-rollout.py and Taskfile.yml at the working tree of 2026-12-10 (outside the bundle)"
    title: "Offline check: each pod uses a ConfigMap with a content hash"
  - id: plan-test-credential
    resource: "repository file specs/001-tracer-bullet/plan.md, Complexity Tracking, at the working tree of 2026-12-10 (outside the bundle)"
    title: "Implementation plan: deviation of the test credential (task T191)"
---

This section shows the infrastructure that runs the framework in dev, test, and prod, and maps
each building block to it.[^arc42-section-7]
The building blocks are those of the [Building Block View](05-building-block-view.md).

## Infrastructure Level 1

```mermaid
flowchart TB
  subgraph devm[Developer machine]
    subgraph wsl[WSL2 distro k3s-dev]
      kdev[k3s node: dev]
    end
  end
  subgraph lan[Internal network 192.168.1.0/24]
    kci[k3s-ci node: test]
    subgraph kapps[k3s-apps node: prod]
      argo[ArgoCD]
    end
  end
  argo -- deploys --> kci
  argo -- deploys --> kapps
  kci -- HTTPS 443 --> model[Model provider]
  kapps -- HTTPS 443 --> model
```

| Element | dev | test | prod |
| --- | --- | --- | --- |
| Node | k3s v1.36.5+k3s1 in WSL2 distro `k3s-dev` on the developer machine[^dev-readme] | Cluster `k3s-ci` (Hyper-V VM)[^owner-decisions] | Cluster `k3s-apps` (Hyper-V VM)[^owner-decisions] |
| Node size | Shares the WSL VM memory (15 GiB on the reference host)[^dev-readme] | One node, 8 CPU, about 15 GiB[^plan] | One node, 8 CPU, about 15 GiB[^plan] |
| Deployment | `install.sh`; then `tools/promote.sh dev <ci-run-id>` and `kubectl apply -k` of the dev overlays[^dev-readme] | `tools/promote.sh test <ci-run-id>`, commit and push; ArgoCD on k3s-apps syncs[^test-readme] | `tools/promote.sh prod` copies the test digests after a passed `evals-test` gate, commit and push; ArgoCD on k3s-apps syncs[^promote][^prod-readme] |
| Sandbox runtime | Kata, runtime class `kata-qemu-runtime-rs` (kata-deploy 4.4.0)[^dev-readme][^overlays] | Same[^overlays] | Same[^overlays] |
| Model upstream of the broker | Mock model[^overlays] | Mock model[^overlays] | `https://api.anthropic.com`[^overlays] |
| Credential | Developer's own subscription token[^constitution-v3-0-1][^overlays] | Random value of kind `api_key`, not an Anthropic API key: the upstream is the mock model.[^overlays][^test-readme] This deviates from the constitution (an API key per environment).[^constitution-v3-0-1][^plan-test-credential] | Anthropic API key (prod)[^constitution-v3-0-1] |
| Access to UI and API | `kubectl port-forward` on `127.0.0.1`[^access-rules] | NodePort 30880 (control-api) and 30881 (UI) from the internal network. The UI calls the control-api edge; control-api allows the UI origin (CORS).[^access-rules][^test-readme] | Traefik with allowlist `lan-only`. One origin: `/v1` goes to control-api, all other paths to the UI, so no CORS.[^access-rules][^test-readme] |

**Motivation.**

* Exactly three environments. Credentials, execution history, and data do not cross them.[^constitution-v3-0-1]
* The same distribution (k3s) and the same Kata runtime class in all three, so test shows prod behaviour.[^plan]
* dev runs k3s in its own WSL2 distro, because Kata in k3d failed: the k3d node has no systemd.[^dev-readme]
* One node per environment fits the efficiency goal. One PostgreSQL server per environment hosts all databases.[^plan]

**Quality and performance features.**

* Network: default-deny in namespaces `platform`, `agents`, and `agents-sandbox`. Each allowed path is an explicit NetworkPolicy.[^network-policies]
* No public ingress and no TLS. The UI and the API are reachable only from the developer machine (dev) or the internal network (test, prod).[^access-rules]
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
| dev | Running[^dev-readme] | Running the images of CI run `48578016966` (commit `1b3c9d5`), the same digests as test.[^overlays] All end-to-end scripts and UI browser tests passed with them on 2026-12-10 (stack checked at commit `5de7bfb`).[^dev-readme] |
| test | Running: `postgres-test`, `temporal-test` Synced and Healthy (2026-12-08)[^test-readme] | Running (2026-12-10): images of CI run `48578016966` (commit `1b3c9d5`), overlays at commit `1fabedf`, network fix `5de7bfb`. All Applications Synced and Healthy. All end-to-end scripts and UI browser tests passed.[^test-readme] |
| prod | Running: `postgres-prod`, `temporal-prod` Synced and Healthy (2026-12-08)[^prod-readme] | Not deployed. The Applications exist in the repository (`argocd-services.yaml`) but are not applied.[^argocd-services-prod] The prod overlays still pin the placeholder registry `registry.invalid` until the first `tools/promote.sh prod`.[^overlays][^prod-readme] |

* CI builds each image once on a push to `main` or `001-tracer-bullet`. It pushes the image to `ghcr.io/scrollout/<name>` and publishes the artifact `image-digests`.[^ci][^test-readme]
* A push that changes only overlay image pins (a promotion commit) skips the build, test, and image jobs; the overlay checks still run. A newer run on a branch cancels the older one; runs on `main` are never cancelled (tasks T200, T201).[^ci]
* `tools/promote.sh <environment> <ci-run-id>` writes the CI digests into the overlays of dev or test. The commit is the record.[^promote]
* `tools/promote.sh prod` takes no CI run. It copies the digests of the test overlays into the prod overlays. It refuses unless the job `evals-gate-test` passed on a commit whose test overlays pin the same digests. It never copies the mock model.[^promote]
* `task promote` tests this gating offline with a fake `gh`; `task checks` runs it.[^promote-test]
* In test, one ArgoCD Application per deployable syncs the overlays from the branch. `agents-test` adds the default ServiceAccounts with the pull Secret and the test-only mock model.[^argocd-services]
* In prod, the same Applications exist with the suffix `-prod`. `agents-prod` adds the default ServiceAccounts with the pull Secret, without the mock model.[^argocd-services-prod]
* The schema migrations run as ArgoCD PreSync hooks.[^test-readme]
* One-time Secrets per cluster, never in git: `ghcr-pull`, the ingest key, and the broker credential.[^test-readme]

## Infrastructure Level 2

### Namespace platform

| Element | dev | test | prod |
| --- | --- | --- | --- |
| PostgreSQL 16.6 StatefulSet, PVC `local-path` | 5 GiB[^dev-readme] | 10 GiB[^test-readme] | 20 GiB[^prod-readme] |
| Temporal (Helm chart 1.9.0, server 1.32.3); persistence and visibility on PostgreSQL | `numHistoryShards` 4[^dev-readme] | 128[^test-readme] | 128[^prod-readme] |
| Temporal namespace `default`, retention | 72h[^versions] | 72h[^test-readme] | 168h[^prod-readme] |
| OpenTelemetry Collector (chart 0.184.3), OTLP/HTTP 4318, `debug` exporter, no backend | Yes[^dev-readme] | Yes[^test-readme] | Yes[^prod-readme] |

PostgreSQL databases: `temporal`, `temporal_visibility`, `control_api`, `credential_broker`.[^dev-readme]

### Version pins

* PostgreSQL: one pin in `deploy/environments/base/kustomization.yaml`.[^versions]
* Temporal and collector charts: `deploy/environments/dev/versions.env`. The test and prod ArgoCD Applications repeat them.[^versions][^argocd-apps]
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
not from a branch on the environment name.[^constitution-v3-0-1] The Kustomize overlays
(`deploy/overlays/{dev,test,prod}`) set only environment variables and image pins.[^overlays][^plan]

Each generated ConfigMap name ends with a content hash. A config-only change gives a new name, so
the pods roll after an ArgoCD sync.[^overlays] `task config-rollout` renders each overlay offline
and fails if a pod uses a ConfigMap without the hash. CI runs it.[^config-rollout][^ci]

[^arc42-section-7]: arc42 template (EN), section 7: Deployment View
[^constitution-v3-0-1]: Project constitution v3.0.1
[^owner-decisions]: Owner decisions (session notes)
[^plan]: Implementation plan: Tracer Bullet (Technical Context, Complexity Tracking)
[^dev-readme]: Dev environment: k3s in WSL2, platform, services, end-to-end records
[^test-readme]: Test platform: install steps and status
[^prod-readme]: Prod platform: install steps, status, and the services steps
[^versions]: Version pins of the platform
[^check-pins]: Offline check of the version pins
[^network-policies]: Base network policies (namespaces, ports, egress)
[^access-rules]: Access rules for control-api and ui per environment
[^overlays]: Service deployment bases and overlays
[^argocd-apps]: ArgoCD Applications of the platform
[^argocd-services]: ArgoCD Applications of the services in test
[^argocd-services-prod]: ArgoCD Applications of the services in prod
[^promote]: Promotion of CI image digests into the overlays
[^promote-test]: Offline test of the prod gating of tools/promote.sh
[^ci]: CI workflow (image job, config-rollout job)
[^config-rollout]: Offline check: each pod uses a ConfigMap with a content hash
[^plan-test-credential]: Implementation plan: deviation of the test credential (task T191)
