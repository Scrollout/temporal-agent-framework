---
type: Architecture Decision
title: "ADR-0012: k3s hosting and environment mapping"
description: "test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3s in a dedicated WSL2 distro; ArgoCD deploys test and prod; agent sandboxes use Kata runtime classes."
tags: [adr, k3s, kata-containers, environments, deployment]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:59:12Z" }
sources:
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit: two Hyper-V VMs (k3s-apps with ArgoCD, k3s-ci with k3s only); test on k3s-ci, prod on k3s-apps; dev in a WSL2 distro started by hand (not stored in the repository)"
    title: "Owner decisions 2026-12-08: VM roles, environment mapping, dev in a WSL2 distro"
  - id: cluster-inspection
    resource: "read-only kubectl inspection (get nodes, runtimeclass, namespaces, pods; top node) of contexts k3s-apps and k3s-ci in the Claude Code session of 2026-12-08: versions, capacity, workloads, no Kata runtime classes (not stored in the repository)"
    title: "Cluster inspection 2026-12-08: k3s v1.36.5, 8 CPU and 15 GiB per node, no Kata"
  - id: kata-helm
    resource: "https://kata-containers.github.io/kata-containers/helm-configuration/"
    title: "kata-deploy Helm configuration: value k8sDistribution: k3s"
  - id: kata-runtimeclasses
    resource: "https://kata-containers.github.io/kata-containers/kata-deploy-runtimeclasses/"
    title: "kata-deploy runtime classes: class names; hardware virtualization needed"
  - id: kata-install
    resource: "kata-deploy 4.4.0 install and kata-qemu-runtime-rs test-pod run on contexts k3s-ci and k3s-apps in the Claude Code session of 2026-12-08: /dev/kvm with kvm_intel and nested virtualization, guest kernel 6.18.62, ArgoCD pods running (not stored in the repository)"
    title: "Kata install 2026-12-08: kata-deploy 4.4.0, guest kernel 6.18.62 on both clusters"
  - id: kata-dev-test
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/0975d1186897f1a7cd66d621df69f6128b4c399b/specs/001-tracer-bullet/research.md?plain=1#L75-L104"
    title: "research.md R6 T009 result: Kata fails in k3d (no systemd), passes in WSL2 distro"
    last_modified: "2026-12-08T21:10:41+02:00"
  - id: argocd-registration
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/bbecae75dfaef8a44e5441543e3c5d27968de649/deploy/environments/test/README.md?plain=1#L23-L44"
    title: "test README, Register k3s-ci in ArgoCD (verified 2026-12-08): cluster Secret, cluster-admin"
    last_modified: "2026-12-08T21:44:04+02:00"
  - id: kernel-pin
    resource: "kernel log (dmesg) and GRUB/apt changes on k3s-apps and k3s-ci over SSH in the Claude Code session of 2026-12-08, during the prod platform deploy: AppArmor denial on 7.0.0-42, boot 7.0.0-38, kernel packages on hold (not stored in the repository)"
    title: "Kernel 7.0.0-42 AppArmor signal denial; nodes pinned to 7.0.0-38, 2026-12-08"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev on k3s-apps through ArgoCD; WSL2 distro removed; test and prod undeployed"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: accept ADR-0010 to ADR-0015 (not stored in the repository)"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: owner-reasons
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: confirmed the reasons for ADR-0008, ADR-0009, ADR-0012, and ADR-0019 (not stored in the repository)"
    title: "Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed"
  - id: adr-log
    resource: /log.md
    title: "Bundle log: ADR-0012 proposed 2026-12-08, accepted 2026-12-11"
---

# k3s hosting and environment mapping

test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3s in a dedicated WSL2 distro; ArgoCD deploys test and
prod; agent sandboxes use Kata runtime classes.

**Status:** accepted, superseded in part by [ADR-0019](adr-0019-dev-on-k3s-apps-via-argocd.md) (2026-12-10) · **Date:** 2026-12-11 (proposed 2026-12-08) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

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

Credentials, execution history, and data must not cross environments ([Architecture Constraints](../02-architecture-constraints.md)).

## Considered Options

* k3s in each environment: test on k3s-ci, prod on k3s-apps, dev in a dedicated WSL2 distro

## Decision Outcome

Chosen option: "k3s in each environment: test on k3s-ci, prod on k3s-apps, dev in a dedicated WSL2
distro", because the two existing Hyper-V VMs already run k3s,[^cluster-inspection] and Kata runs
on k3s through kata-deploy.[^kata-install][^owner-reasons]

| Environment | Platform |
| --- | --- |
| dev | k3s v1.36.5 in a dedicated WSL2 distro (`k3s-dev`) on the developer machine |
| test | k3s-ci cluster |
| prod | k3s-apps cluster |

* ArgoCD on k3s-apps deploys to test and prod.
* dev, test, and prod use the same Kubernetes distribution: k3s.
* Agent sandboxes run with a Kata runtime class.

The project owner confirmed this mapping.[^owner-decisions]

### Consequences

* Good, because test and prod run on separate machines, so they share no node.
* Neutral, because Kata needs hardware virtualization on each node.[^kata-runtimeclasses] Both
  virtual machines have `/dev/kvm` with the `kvm_intel` module loaded and nested virtualization
  on.[^kata-install]
* Neutral, because kata-deploy 4.4.0 is installed on both clusters in namespace `kata-system`. A
  test pod with runtime class `kata-qemu-runtime-rs` ran guest kernel 6.18.62, not the host
  kernel, on both clusters. ArgoCD pods were running after the install.[^kata-install]
* Neutral, because kata-deploy is installed with the Helm value `k8sDistribution: k3s`.[^kata-helm]
  It creates runtime classes such as `kata-qemu-runtime-rs`, `kata-qemu`, `kata-clh-runtime-rs`,
  and `kata-clh`.[^kata-runtimeclasses] The class for agent sandboxes is not chosen yet.
* Neutral, because Kata inside k3d does not work: kata-deploy needs systemd on the node, and a k3d
  node has none.[^kata-dev-test]
* Neutral, because Kata on k3s in a dedicated WSL2 distro works: a `kata-qemu-runtime-rs` test pod
  ran guest kernel 6.18.62 and was running 9 s after create.[^kata-dev-test] The project owner
  chose this for dev; the distro is started by hand before dev work.[^owner-decisions] Fallback:
  k3s in a Hyper-V virtual machine.
* Bad, because on kernel 7.0.0-42-generic, AppArmor profile `cri-containerd.apparmor.d` denied
  signals between processes in the same container; PostgreSQL did not start on
  k3s-apps.[^kernel-pin] Both nodes boot kernel 7.0.0-38-generic, and the packages
  `linux-generic`, `linux-image-generic`, and `linux-headers-generic` are on hold. Remove the hold
  only after a newer kernel passes the platform deploy on k3s-ci.[^kernel-pin]
* Neutral, because each node has 8 CPU and about 15 GiB memory for Temporal, PostgreSQL, framework
  services, and agent microVMs.[^cluster-inspection] The budget evals set how many agents fit.
* Neutral, because ArgoCD on k3s-apps has k3s-ci registered as cluster `k3s-ci` through a
  declarative cluster Secret and a `cluster-admin` service account on k3s-ci; k3s-apps reaches the
  k3s-ci API server.[^argocd-registration]

## More Information

**Superseded in part (2026-12-10).** The dev part of this decision is superseded by
[ADR-0019](adr-0019-dev-on-k3s-apps-via-argocd.md): dev runs on k3s-apps through ArgoCD, and the
WSL2 distro k3s-dev is removed. test and prod are undeployed; their mapping to k3s-ci and k3s-apps
stays the plan for a redeploy.[^adr-0019]

[^owner-decisions]: Owner decisions 2026-12-08: VM roles, environment mapping, dev in a WSL2 distro
[^cluster-inspection]: Cluster inspection 2026-12-08: k3s v1.36.5, 8 CPU and 15 GiB per node, no Kata
[^kata-helm]: kata-deploy Helm configuration: value k8sDistribution: k3s
[^kata-runtimeclasses]: kata-deploy runtime classes: class names; hardware virtualization needed
[^kata-install]: Kata install 2026-12-08: kata-deploy 4.4.0, guest kernel 6.18.62 on both clusters
[^kata-dev-test]: research.md R6 T009 result: Kata fails in k3d (no systemd), passes in WSL2 distro
[^argocd-registration]: test README, Register k3s-ci in ArgoCD (verified 2026-12-08): cluster Secret, cluster-admin
[^kernel-pin]: Kernel 7.0.0-42 AppArmor signal denial; nodes pinned to 7.0.0-38, 2026-12-08
[^adr-0019]: ADR-0019: dev on k3s-apps through ArgoCD; WSL2 distro removed; test and prod undeployed
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^owner-reasons]: Owner decision 2026-12-11: reasons for ADR-0008, 0009, 0012, 0019 confirmed
[^adr-log]: Bundle log: ADR-0012 proposed 2026-12-08, accepted 2026-12-11
