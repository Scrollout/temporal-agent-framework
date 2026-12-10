---
type: Architecture Decision
title: "ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed"
description: "dev moves from the WSL2 distro k3s-dev to the k3s-apps cluster, synced by ArgoCD and reachable on the LAN only; test and prod are undeployed but stay in the repository; this supersedes the dev part of ADR-0012."
tags: [adr, k3s, argocd, environments, deployment]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:59:12Z" }
sources:
  - id: owner-decision-dev-move
    resource: "decisions of the project owner in the Claude Code session of 2026-12-10, relayed to the agent that wrote this change: undeploy test and prod, run dev through ArgoCD on k3s-apps; not stored in the repository"
    title: "Owner decision 2026-12-10: undeploy test and prod, move dev to ArgoCD on k3s-apps"
  - id: dev-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/dev/README.md
    title: "dev README: promote.sh dev, dev values, k3s-dev removed, worker restart step, baselines from k3s-dev"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: dev-argocd
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/9bb01e53909c27223441ea39f08a64405599087a/deploy/environments/dev
    title: "dev argocd-application.yaml, argocd-services.yaml, network/edge.yaml: nine -dev Applications, LAN NodePorts"
    last_modified: "2026-12-10T21:19:05+02:00"
  - id: undeploy
    resource: "kubectl deletion on 2026-12-10, after the owner decision of that day: test and prod ArgoCD Applications (with the resources finalizer) and namespaces agents, agents-sandbox, platform on k3s-ci and k3s-apps; not stored in the repository"
    title: "Undeploy of test and prod on k3s-ci and k3s-apps, 2026-12-10"
  - id: adr-0012
    resource: /architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md
    title: "ADR-0012: dev on k3s in WSL2 by hand; test on k3s-ci, prod platform on k3s-apps via ArgoCD"
  - id: spec-fr-017
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/afd68c1d552529537b08c63b83eb316ac21fbddd/specs/001-tracer-bullet/spec.md?plain=1#L167-L169"
    title: "spec.md FR-017: single user without login, reachable only from the internal network"
    last_modified: "2026-12-08T19:23:47+02:00"
  - id: tasks-t208
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/642b817a150c48c3475000884631ff1e8fd4d009/specs/001-tracer-bullet/tasks.md?plain=1#L456"
    title: "tasks.md T208 (done): worker exits with an error when its Temporal namespace is missing"
    last_modified: "2026-12-10T22:28:12+02:00"
  - id: adr-0010
    resource: /architecture/decisions/adr-0010-local-temporal-in-containers.md
    title: "ADR-0010: a full Temporal service in dev"
  - id: owner-reasons
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: confirmed the reasons for ADR-0008, ADR-0009, ADR-0012, and ADR-0019 (not stored in the repository)"
    title: "Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-10: ADR-0019 added as draft (proposed)"
---

# dev on k3s-apps through ArgoCD; test and prod undeployed

dev moves from the WSL2 distro k3s-dev to the k3s-apps cluster, synced by ArgoCD and reachable on
the LAN only. test and prod are undeployed but stay in the repository. This supersedes the dev
part of [ADR-0012](adr-0012-k3s-hosting-and-environment-mapping.md).

**Status:** proposed · **Date:** 2026-12-10 · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

[ADR-0012](adr-0012-k3s-hosting-and-environment-mapping.md) put dev on k3s in a WSL2 distro on the
developer machine, applied by hand. test ran on k3s-ci and the prod platform on k3s-apps, both
through ArgoCD on k3s-apps.[^adr-0012] The project owner decided on 2026-12-10 to undeploy test and
prod and to run dev through ArgoCD on k3s-apps.[^owner-decision-dev-move]

## Considered Options

* dev on k3s-apps through ArgoCD; test and prod undeployed

## Decision Outcome

Chosen option: "dev on k3s-apps through ArgoCD; test and prod undeployed", because one GitOps flow
(ArgoCD) then deploys every environment with no manifests applied by hand, dev is reachable on the
LAN, and the developer machine no longer hosts a cluster.[^owner-reasons]

* dev runs on cluster k3s-apps, in namespaces `platform`, `agents`, and `agents-sandbox`. ArgoCD on
  the same cluster syncs nine Applications with suffix `-dev` from the branch; the destination is
  the in-cluster API.[^dev-argocd]
* Deploy to dev: `tools/promote.sh dev <ci-run-id>`, then commit and push. ArgoCD syncs.[^dev-readme]
* dev keeps its values: 4 history shards, the subscription token as credential, the mock model as
  default upstream, the Agent SDK runner backend.[^dev-readme]
* The UI and control-api are reachable from `192.168.1.0/24` only, on NodePorts 30881 and 30880 of
  node 192.168.1.51. There is no public route, because the app has no sign-in.[^dev-argocd][^spec-fr-017]
* test and prod are undeployed: their Applications and namespaces, with PVC data, are deleted. Their
  files, overlays, promotion and CI gate stay in the repository.[^undeploy][^owner-decision-dev-move]
* The WSL2 distro k3s-dev is removed.[^dev-readme]

### Consequences

* Good, because dev no longer depends on a distro that is started by hand, and it deploys the same
  way as test.[^dev-readme]
* Bad, because dev and prod use the same namespaces on k3s-apps. Before a prod redeploy, dev must
  move or be undeployed.[^dev-argocd]
* Bad, because the `evals-test` gate and SC-007 records in test cannot run while test is
  undeployed, so `tools/promote.sh prod` gets no new gate.[^undeploy]
* Neutral, because the dev budget baselines were measured on k3s-dev, not on k3s-apps.[^dev-readme]
* Bad, because on a fresh install, agent-runtime must restart after the Temporal namespace exists:
  its worker shuts down without exiting when the namespace is missing.[^dev-readme]

## More Information

It supersedes the dev part of [ADR-0012](adr-0012-k3s-hosting-and-environment-mapping.md).
It supersedes in part [ADR-0010](adr-0010-local-temporal-in-containers.md): dev no longer runs on
each developer's machine. A full Temporal service in dev stays in force.[^adr-0010]

**Amendment (2026-12-10).** The Bad consequence "agent-runtime must restart after the Temporal
namespace exists" is resolved by task T208: the worker waits for the namespace, and it exits with
an error if the namespace stays missing.[^tasks-t208]

[^owner-decision-dev-move]: Owner decision 2026-12-10: undeploy test and prod, move dev to ArgoCD on k3s-apps
[^dev-readme]: dev README: promote.sh dev, dev values, k3s-dev removed, worker restart step, baselines from k3s-dev
[^dev-argocd]: dev argocd-application.yaml, argocd-services.yaml, network/edge.yaml: nine -dev Applications, LAN NodePorts
[^undeploy]: Undeploy of test and prod on k3s-ci and k3s-apps, 2026-12-10
[^adr-0012]: ADR-0012: dev on k3s in WSL2 by hand; test on k3s-ci, prod platform on k3s-apps via ArgoCD
[^spec-fr-017]: spec.md FR-017: single user without login, reachable only from the internal network
[^tasks-t208]: tasks.md T208 (done): worker exits with an error when its Temporal namespace is missing
[^adr-0010]: ADR-0010: a full Temporal service in dev
[^owner-reasons]: Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed
[^adr-log]: Bundle log 2026-12-10: ADR-0019 added as draft (proposed)
