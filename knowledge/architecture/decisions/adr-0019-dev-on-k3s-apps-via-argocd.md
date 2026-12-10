---
type: Architecture Decision
title: "ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed"
description: "dev moves from the WSL2 distro k3s-dev to the k3s-apps cluster, synced by ArgoCD and reachable on the LAN only; test and prod are undeployed but stay in the repository; this supersedes the dev part of ADR-0012."
tags: [adr, k3s, argocd, environments, deployment]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T19:44:07Z" }
sources:
  - id: owner-decision-dev-move
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-10, relayed to the agent that wrote this change (not stored in the repository)"
    title: "Owner decision: undeploy test and prod, move dev to ArgoCD on k3s-apps"
  - id: dev-readme
    resource: "repository file deploy/environments/dev/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Dev environment: ArgoCD on k3s-apps, setup, reference result"
  - id: dev-argocd
    resource: "repository files deploy/environments/dev/argocd-application.yaml, argocd-services.yaml, apply-application.sh and network/ at commit 9bb01e5 (outside the bundle)"
    title: "Dev ArgoCD Applications and network overlay"
  - id: undeploy
    resource: "kubectl deletion of the test and prod ArgoCD Applications (with the resources finalizer) and of namespaces agents, agents-sandbox, platform on k3s-ci and k3s-apps, 2026-12-10"
    title: "Undeploy of test and prod, 2026-12-10"
  - id: adr-0012
    resource: /architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md
    title: "ADR-0012: k3s hosting and environment mapping"
  - id: spec-fr-017
    resource: "repository file specs/001-tracer-bullet/spec.md, FR-017, at the working tree of 2026-12-10 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (FR-017, access without sign-in)"
---

dev moves from the WSL2 distro k3s-dev to the k3s-apps cluster, synced by ArgoCD and reachable on
the LAN only. test and prod are undeployed but stay in the repository. This supersedes the dev
part of [ADR-0012](adr-0012-k3s-hosting-and-environment-mapping.md).

## Context

[ADR-0012](adr-0012-k3s-hosting-and-environment-mapping.md) put dev on k3s in a WSL2 distro on the
developer machine, applied by hand. test ran on k3s-ci and the prod platform on k3s-apps, both
through ArgoCD on k3s-apps.[^adr-0012] The project owner decided on 2026-12-10 to undeploy test and
prod and to run dev through ArgoCD on k3s-apps.[^owner-decision-dev-move]

## Decision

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

## Consequences

* dev no longer depends on a distro that is started by hand, and it deploys the same way as test.[^dev-readme]
* dev and prod use the same namespaces on k3s-apps. Before a prod redeploy, dev must move or be undeployed.[^dev-argocd]
* The `evals-test` gate and SC-007 records in test cannot run while test is undeployed, so `tools/promote.sh prod` gets no new gate.[^undeploy]
* The dev budget baselines were measured on k3s-dev, not on k3s-apps.[^dev-readme]
* On a fresh install, agent-runtime must restart after the Temporal namespace exists: its worker shuts down
  without exiting when the namespace is missing.[^dev-readme]

[^owner-decision-dev-move]: Owner decision: undeploy test and prod, move dev to ArgoCD on k3s-apps
[^dev-readme]: Dev environment: ArgoCD on k3s-apps, setup, reference result
[^dev-argocd]: Dev ArgoCD Applications and network overlay
[^undeploy]: Undeploy of test and prod, 2026-12-10
[^adr-0012]: ADR-0012: k3s hosting and environment mapping
[^spec-fr-017]: Feature specification: Tracer Bullet (FR-017, access without sign-in)
