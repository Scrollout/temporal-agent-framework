---
type: Architecture Decision
title: "ADR-0020: Renovate and OSV-Scanner for dependency updates and vulnerability checks"
description: "Self-hosted Renovate opens grouped update pull requests; OSV-Scanner checks all lockfiles in task checks and fails CI on a known vulnerability; both replace Dependabot as the primary signal."
tags: [adr, dependencies, security, ci, renovate, osv]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T23:45:07Z" }
sources:
  - id: owner-request
    resource: "requests of the project owner in the Claude Code session of 2026-12-11: find an open-source alternative to Dependabot, run a spike with Renovate and OSV-Scanner, then set them up (not stored in the repository)"
    title: "Owner request 2026-12-11: open-source alternative to Dependabot, spike, setup"
  - id: spike
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1e372629642238dab920ede0b5e39853029be591/tools/spikes/deps-update/README.md"
    title: "Spike README: OSV-Scanner found 6 advisories incl. 2 RustSec; Renovate found 240 deps, 51 updates, 13 branches"
    last_modified: "2026-12-11T01:38:43+02:00"
  - id: renovate-config
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1e372629642238dab920ede0b5e39853029be591/renovate.json"
    title: "renovate.json: skip overlays and own images, argocd manager, no Node or PostgreSQL majors, groups per component"
    last_modified: "2026-12-11T01:38:43+02:00"
  - id: osv-config
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1e372629642238dab920ede0b5e39853029be591/osv-scanner.toml"
    title: "osv-scanner.toml: chrono and unsafe-libyaml ignored until 2027-03-11, with reasons"
    last_modified: "2026-12-11T01:38:43+02:00"
  - id: renovate-workflow
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/90a16de53f773691ec51292bdcc4ba37f801f9fd/.github/workflows/renovate.yml"
    title: "renovate.yml: weekly and manual runs with a 1-hour GitHub App token; skipped without the app"
    last_modified: "2026-12-11T01:45:07+02:00"
  - id: adr-log
    resource: /log.md
    title: "Directory update log of the bundle (proposal and approval dates of ADRs)"
---

# Renovate and OSV-Scanner for dependency updates and vulnerability checks

Self-hosted Renovate opens grouped update pull requests; OSV-Scanner checks all lockfiles in
`task checks` and fails CI on a known vulnerability.

**Status:** proposed · **Date:** 2026-12-11 · **Decision-makers:** project owner[^owner-request][^adr-log]

## Context and Problem Statement

Since the repository became public, Dependabot reports vulnerabilities on the default branch. Its
alerts and update scheduling run only as a GitHub service. The project owner asked for an
open-source alternative.[^owner-request] The repository pins dependencies in Cargo, npm,
Containerfiles, Kustomize, ArgoCD Applications, GitHub Actions, rust-toolchain, and pip files.
Overlay image digests are written only by `tools/promote.sh`.

## Decision Drivers

* Open-source tools that run under the project's control.
* Coverage of every dependency type in the repository, including RustSec advisories.
* A vulnerability check that fails CI, with explicit, expiring exceptions.
* No changes to the promotion flow and to the pinned platform versions (ADR-0011).

## Considered Options

* Renovate (self-hosted) and OSV-Scanner in `task checks`
* Dependabot only
* Trivy or Grype for scanning

## Decision Outcome

Chosen option: "Renovate (self-hosted) and OSV-Scanner in `task checks`", because the spike showed
that both cover the repository: OSV-Scanner read all 8 lockfiles in about 7 s and found the 4 npm
advisories that Dependabot reported plus 2 RustSec advisories that it did not; Renovate found 240
dependencies of 7 types.[^spike]

* `task vulns` runs OSV-Scanner 2.7.1 over all lockfiles. It is part of `task checks`; CI installs
  the pinned binary with a SHA-256 check.
* An exception is an entry in `osv-scanner.toml` with a reason and an expiry date. On expiry, the
  check fails again.[^osv-config]
* Renovate skips the overlay digests and the own images, reads the ArgoCD Applications, blocks major
  updates of Node and PostgreSQL, and groups updates per component. Platform pins form one group
  that is never merged automatically.[^renovate-config]
* Renovate runs weekly from a workflow. It authenticates as a private GitHub App installed on this
  repository only, with a 1-hour token per run. The built-in `GITHUB_TOKEN` is not enough: its pull
  requests start no CI, and it cannot change workflow files. Without the app, the job is
  skipped.[^renovate-workflow]

### Consequences

* Good, because unmaintained Rust crates and npm advisories show up in the same check.
* Good, because update pull requests run the normal CI, per component.
* Neutral, because Dependabot alerts can stay on as a second signal; they do not conflict.
* Bad, because the owner must create the GitHub App once (write access to contents, pull requests,
  issues, and workflows) and keep its private key in a repository secret.
* Bad, because the two unmaintained crates (chrono through the Temporal SDK, unsafe-libyaml through
  serde_yaml) are accepted until 2027-03-11 and need a decision by then.[^osv-config]

### Confirmation

* `task checks` fails on a known vulnerability that `osv-scanner.toml` does not ignore.
* The Renovate dependency dashboard issue lists the open updates after the first run.

## Pros and Cons of the Options

### Dependabot only

* Good, because it needs no setup.
* Bad, because it missed the RustSec advisories, and its alerting runs only as a GitHub service.

### Trivy or Grype for scanning

* Good, because they also scan container images.
* Bad, because they are larger than OSV-Scanner for a lockfile check, and they open no update pull
  requests.

## More Information

The spike method, commands, and results are in `tools/spikes/deps-update/README.md`.[^spike]

[^owner-request]: Owner request 2026-12-11: open-source alternative to Dependabot, spike, setup
[^spike]: Spike README: OSV-Scanner found 6 advisories incl. 2 RustSec; Renovate found 240 deps, 51 updates, 13 branches
[^renovate-config]: renovate.json: skip overlays and own images, argocd manager, no Node or PostgreSQL majors, groups per component
[^osv-config]: osv-scanner.toml: chrono and unsafe-libyaml ignored until 2027-03-11, with reasons
[^renovate-workflow]: renovate.yml: weekly and manual runs with a 1-hour GitHub App token; skipped without the app
[^adr-log]: Directory update log of the bundle (proposal and approval dates of ADRs)
