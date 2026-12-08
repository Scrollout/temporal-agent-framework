---
type: Architecture Decision
title: "ADR-0012: k3s hosting and environment mapping"
description: "test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3d; ArgoCD deploys test and prod; agent sandboxes use Kata runtime classes."
tags: [adr, k3s, kata-containers, environments, deployment]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T17:07:45Z" }
sources:
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: cluster-inspection
    resource: "read-only kubectl inspection (get nodes, runtimeclass, namespaces, pods; top node) of contexts k3s-apps and k3s-ci on 2026-12-08"
    title: "Cluster inspection, 2026-12-08"
  - id: kata-helm
    resource: "https://kata-containers.github.io/kata-containers/helm-configuration/"
    title: "Kata Containers: kata-deploy Helm configuration"
  - id: kata-runtimeclasses
    resource: "https://kata-containers.github.io/kata-containers/kata-deploy-runtimeclasses/"
    title: "Kata Containers: kata-deploy runtime classes"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: kata-install
    resource: "kata-deploy install and test-pod run on contexts k3s-ci and k3s-apps on 2026-12-08"
    title: "Kata install and test, 2026-12-08"
---

test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3d; ArgoCD deploys test and
prod; agent sandboxes use Kata runtime classes.

## Context

The project has two Hyper-V virtual machines, k3s-apps and k3s-ci. k3s-apps runs ArgoCD; k3s-ci
runs k3s only.[^owner-decisions] Inspection on 2026-12-08 found:[^cluster-inspection]

| | k3s-apps | k3s-ci |
| --- | --- | --- |
| k3s | v1.36.5+k3s1, single node | v1.36.5+k3s1, single node |
| OS | Ubuntu 26.04.1 LTS | Ubuntu 26.04.1 LTS |
| Container runtime | containerd 2.3.4 | containerd 2.3.4 |
| Capacity | 8 CPU, about 15 GiB memory | 8 CPU, about 15 GiB memory |
| Workloads | ArgoCD, cert-manager, Headlamp | GitHub Actions Runner Controller, a registry, Headlamp |
| Kata runtime classes | None | None |

Credentials, execution history, and data must not cross environments.[^constitution]

## Decision

| Environment | Platform |
| --- | --- |
| dev | k3d (k3s in Docker) on the developer machine |
| test | k3s-ci cluster |
| prod | k3s-apps cluster |

* ArgoCD on k3s-apps deploys to test and prod.
* dev, test, and prod use the same Kubernetes distribution: k3s.
* Agent sandboxes run with a Kata runtime class.

The project owner confirmed this mapping.[^owner-decisions]

## Consequences

* test and prod run on separate machines, so they share no node.
* Kata needs hardware virtualization on each node.[^kata-runtimeclasses] Both virtual machines
  have `/dev/kvm` with the `kvm_intel` module loaded and nested virtualization on.[^kata-install]
* kata-deploy 4.4.0 is installed on both clusters in namespace `kata-system`. A test pod with
  runtime class `kata-qemu-runtime-rs` ran guest kernel 6.18.62, not the host kernel, on both
  clusters. ArgoCD pods were running after the install.[^kata-install]
* kata-deploy is installed with the Helm value `k8sDistribution: k3s`.[^kata-helm] It creates
  runtime classes such as `kata-qemu-runtime-rs`, `kata-qemu`, `kata-clh-runtime-rs`, and
  `kata-clh`.[^kata-runtimeclasses] The class for agent sandboxes is not chosen yet.
* Kata inside k3d on a developer machine is not verified. If it does not work: dev runs agent
  sandboxes in k3s in a local virtual machine.
* Each node has 8 CPU and about 15 GiB memory for Temporal, PostgreSQL, framework services, and
  agent microVMs.[^cluster-inspection] The budget evals set how many agents fit.
* ArgoCD must register k3s-ci as a second cluster. This is not done yet.

[^owner-decisions]: Owner decisions (session notes)
[^cluster-inspection]: Cluster inspection, 2026-12-08
[^kata-helm]: Kata Containers: kata-deploy Helm configuration
[^kata-runtimeclasses]: Kata Containers: kata-deploy runtime classes
[^constitution]: Project constitution v3.0.0
[^kata-install]: Kata install and test, 2026-12-08
