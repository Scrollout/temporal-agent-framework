---
type: Architecture Decision
title: "ADR-0012: k3s hosting and environment mapping"
description: "test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3s in a dedicated WSL2 distro; ArgoCD deploys test and prod; agent sandboxes use Kata runtime classes."
tags: [adr, k3s, kata-containers, environments, deployment]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T19:44:07Z" }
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
  - id: kata-dev-test
    resource: "repository file specs/001-tracer-bullet/research.md, R6 result of task T009 (k3d runs 1-2, WSL2 distro run 3), 2026-12-08 (outside the bundle)"
    title: "Kata in dev: T009 results, 2026-12-08"
  - id: argocd-registration
    resource: "registration of k3s-ci in ArgoCD on k3s-apps with kubectl on 2026-12-08; steps in repository file deploy/environments/test/README.md (outside the bundle)"
    title: "ArgoCD registration of k3s-ci, 2026-12-08"
  - id: kernel-pin
    resource: "kernel log (dmesg) and GRUB/apt changes on k3s-apps and k3s-ci over SSH on 2026-12-08; prod deploy of the platform"
    title: "Kernel 7.0.0-42 AppArmor signal denial and kernel pin, 2026-12-08"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed"
---

test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3s in a dedicated WSL2 distro; ArgoCD deploys test and
prod; agent sandboxes use Kata runtime classes.

**Superseded in part (2026-12-10).** The dev part of this decision is superseded by
[ADR-0019](adr-0019-dev-on-k3s-apps-via-argocd.md): dev runs on k3s-apps through ArgoCD, and the
WSL2 distro k3s-dev is removed. test and prod are undeployed; their mapping to k3s-ci and k3s-apps
stays the plan for a redeploy.[^adr-0019]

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
| dev | k3s v1.36.5 in a dedicated WSL2 distro (`k3s-dev`) on the developer machine |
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
* Kata inside k3d does not work: kata-deploy needs systemd on the node, and a k3d node has
  none.[^kata-dev-test]
* Kata on k3s in a dedicated WSL2 distro works: a `kata-qemu-runtime-rs` test pod ran guest
  kernel 6.18.62 and was running 9 s after create.[^kata-dev-test] The project owner chose this
  for dev; the distro is started by hand before dev work.[^owner-decisions] Fallback: k3s in a
  Hyper-V virtual machine.
* On kernel 7.0.0-42-generic, AppArmor profile `cri-containerd.apparmor.d` denied signals between
  processes in the same container; PostgreSQL did not start on k3s-apps.[^kernel-pin] Both
  nodes boot kernel 7.0.0-38-generic, and the packages `linux-generic`, `linux-image-generic`,
  and `linux-headers-generic` are on hold. Remove the hold only after a newer kernel passes the
  platform deploy on k3s-ci.[^kernel-pin]
* Each node has 8 CPU and about 15 GiB memory for Temporal, PostgreSQL, framework services, and
  agent microVMs.[^cluster-inspection] The budget evals set how many agents fit.
* ArgoCD on k3s-apps has k3s-ci registered as cluster `k3s-ci` through a declarative cluster
  Secret and a `cluster-admin` service account on k3s-ci; k3s-apps reaches the k3s-ci API
  server.[^argocd-registration]

[^owner-decisions]: Owner decisions (session notes)
[^cluster-inspection]: Cluster inspection, 2026-12-08
[^kata-helm]: Kata Containers: kata-deploy Helm configuration
[^kata-runtimeclasses]: Kata Containers: kata-deploy runtime classes
[^constitution]: Project constitution v3.0.0
[^kata-install]: Kata install and test, 2026-12-08
[^kata-dev-test]: Kata in dev: T009 results, 2026-12-08
[^argocd-registration]: ArgoCD registration of k3s-ci, 2026-12-08
[^kernel-pin]: Kernel 7.0.0-42 AppArmor signal denial and kernel pin, 2026-12-08
[^adr-0019]: ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed
