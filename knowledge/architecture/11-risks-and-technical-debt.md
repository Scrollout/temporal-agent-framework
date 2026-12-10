---
type: Architecture Section
title: "11. Risks and Technical Debts"
description: "arc42 section 11: identified technical risks and technical debts, ordered by priority."
tags: [arc42, architecture, arc42-section-11]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T21:06:00Z" }
sources:
  - id: arc42-section-11
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/11_technical_risks.adoc
    title: "arc42 template (EN), section 11: Risks and Technical Debts"
  - id: agent-sdk-overview
    resource: "https://code.claude.com/docs/en/agent-sdk/overview"
    title: "Claude Agent SDK overview"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
  - id: twelve-factor-x
    resource: "https://12factor.net/dev-prod-parity"
    title: "The Twelve-Factor App: X. Dev/prod parity"
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: temporal-persistence
    resource: "https://docs.temporal.io/temporal-service/persistence"
    title: "Temporal docs: Persistence"
    last_modified: "2026-12-02"
  - id: versions
    resource: "repository files deploy/environments/dev/versions.env, deploy/environments/base/kustomization.yaml, and deploy/environments/base/check-pins.sh at commit 35623a2 (outside the bundle)"
    title: "Version pins of the platform and their check"
  - id: overlays
    resource: "repository directories services/*/deploy/overlays/ and apps/ui/deploy/overlays/ at the working tree of 2026-12-10 (outside the bundle)"
    title: "Service overlays (image pins)"
  - id: argocd-apps
    resource: "repository files deploy/environments/{test,prod}/argocd-application.yaml at commit 35623a2 (outside the bundle)"
    title: "ArgoCD Applications of the platform"
  - id: network-policies
    resource: "repository file deploy/environments/base/network/network-policies.yaml at commit 35623a2 (outside the bundle)"
    title: "Base network policies (DNS decision)"
  - id: access-rules
    resource: "repository files deploy/environments/{test,prod}/network/access.yaml at commit 35623a2 (outside the bundle)"
    title: "Access rules for control-api and ui (no TLS)"
  - id: spec
    resource: "repository file specs/001-tracer-bullet/spec.md at commit 35623a2 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (FR-017)"
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: Telemetry export and OpenTelemetry Collector"
  - id: adr-0016
    resource: /architecture/decisions/adr-0016-verus-formal-verification.md
    title: "ADR-0016: Verus for formal verification of security-critical Rust logic"
  - id: evals
    resource: "repository files tools/evals/README.md and tools/evals/RUBRIC.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Evals: budgets per environment, gate, CI gate on test"
  - id: test-readme
    resource: "repository file deploy/environments/test/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Test environment: services, reference result, open items"
  - id: dev-readme
    resource: "repository file deploy/environments/dev/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Dev environment: services and end-to-end records"
  - id: prod-readme
    resource: "repository file deploy/environments/prod/README.md at the working tree of 2026-12-10 (outside the bundle)"
    title: "Prod environment: services steps and open items"
  - id: promote
    resource: "repository files tools/promote.sh, tools/checks/test-promote.sh, and deploy/environments/prod/argocd-services.yaml at the working tree of 2026-12-10 (outside the bundle)"
    title: "Prod promotion gated by the evals-test job, and the prod service Applications"
  - id: spec-fr-007b
    resource: "repository file specs/001-tracer-bullet/spec.md, requirement FR-007b, at the working tree of 2026-12-10 (outside the bundle)"
    title: "Feature specification: Tracer Bullet (FR-007b, run limit per environment)"
  - id: run-limit-queries
    resource: "repository files services/control-api/queries/runs/count_running.sql and services/control-api/queries/runs/lock_starts.sql at the working tree of 2026-12-10 (outside the bundle)"
    title: "control-api queries: count running runs, start lock"
  - id: owner-decision-run-limit
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-10, relayed to the agent that wrote this change (not stored in the repository)"
    title: "Owner decision: keep the run limit per owner until sign-in"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: Data ownership, row-level security, and column-level security"
  - id: plan-test-credential
    resource: "repository file specs/001-tracer-bullet/plan.md, Complexity Tracking, at the working tree of 2026-12-10 (outside the bundle)"
    title: "Implementation plan: deviation of the test credential (task T191)"
  - id: broker-test-overlay
    resource: "repository file services/credential-broker/deploy/overlays/test/kustomization.yaml at the working tree of 2026-12-10 (outside the bundle)"
    title: "credential-broker test overlay (upstream: mock model)"
  - id: research-r4
    resource: "repository file specs/001-tracer-bullet/research.md, R4, at the working tree of 2026-12-10 (outside the bundle)"
    title: "Research R4: credential delegation (API-key path not tested live)"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed"
  - id: worker-main
    resource: "repository file services/agent-runtime/cmd/worker/main.rs at commits 9bb01e5 (fault) and cd53bb8 (fix, task T208), and the agent-runtime log on k3s-apps of 2026-12-10 (outside the bundle)"
    title: "agent-runtime worker entry point; worker shutdown on a missing Temporal namespace"
---

This section lists the known technical risks and technical debts of the framework, ordered by
priority, with the measure for each one.[^arc42-section-11]

## Risks

The project owner set the priority of risks 1 to 4: 1 is the highest.[^owner-decisions]

| Priority | Risk | Detail | Measure |
| --- | --- | --- | --- |
| 1 | Provider terms for subscription credentials | Anthropic states that, unless previously approved, third-party developers may not offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.[^agent-sdk-overview] The broker stores and forwards the dev subscription token. | Subscription credentials only in dev, for the developer's own use; test and prod reject them.[^constitution-v3-0-1] The owner accepts the risk for dev only ([ADR-0002](decisions/adr-0002-credentials-per-environment.md)).[^owner-decisions] |
| 2 | Dev environment parity | Twelve-Factor factor X asks for the same type and version of backing services in all environments.[^twelve-factor-x] | Mitigated: dev runs a full Temporal service ([ADR-0010](decisions/adr-0010-local-temporal-in-containers.md)). Pins: PostgreSQL 16.6 in `base/kustomization.yaml`; Temporal chart 1.9.0 (server 1.32.3) in `dev/versions.env`; `check-pins.sh` checks the dev, test, and prod Applications against them.[^versions] |
| 3 | Unspecified implementation detail | Implementation rules moved out of the constitution are not in force until specs cover them.[^constitution-extract] | Each later spec takes over the rules it needs. |
| 4 | Visibility volume in prod | Temporal recommends Elasticsearch or OpenSearch as the visibility store for high-volume production.[^temporal-persistence] | Planned fallback: OpenSearch, triggered by the budget evals ([ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md)).[^owner-decisions] |
| 5 | DNS from the sandbox | A sandbox may query CoreDNS, so it can resolve the broker name. DNS queries can leak data.[^network-policies] | Inject the broker address through `hostAliases` and delete the `sandbox-dns` rule.[^network-policies] |
| 6 | No sign-in and no TLS | The tracer bullet serves one user without sign-in. Network rules are the only access control, and traffic is plain HTTP.[^spec][^access-rules] | Add sign-in and TLS in a later feature.[^access-rules] |

**Assumption:** the order of risks 5 and 6 is not set by the owner.

## Technical Debts

The owner has not set the order of the debts. They are listed by their effect on the path dev → test → prod.

| Debt | Detail | Measure |
| --- | --- | --- |
| test and prod undeployed | Since 2026-12-10 only dev runs, on k3s-apps.[^adr-0019] The `evals-test` gate needs the test stack, so no promotion to prod can pass it, and no new SC-007 record in test is possible. dev and prod use the same namespaces on k3s-apps.[^adr-0019][^test-readme] | Redeploy test with the steps at the top of `test/README.md` before the next prod promotion. Move or undeploy dev before a prod deploy.[^test-readme][^prod-readme] |
| Worker stays Ready when its Temporal namespace is missing (resolved) | If agent-runtime started before the Temporal namespace existed, its worker stopped, but the process kept running and the pod stayed Ready. Runs then never started.[^worker-main] | Resolved by task T208 (CI run `48641910108`, on dev since commit `99e510d`): the worker waits about 30 s for the namespace, and exits 1 if it is still missing or if the worker stops without a shutdown signal; the kubelet restarts it.[^worker-main] |
| Services not deployed in prod | test runs the services through ArgoCD with the CI digests.[^test-readme] The prod path exists in the repository: `tools/promote.sh prod` copies the test digests only after a passed `evals-gate-test` job, and `prod/argocd-services.yaml` holds the service Applications.[^promote] Nothing is applied: the prod overlays still pin the placeholder registry `registry.invalid`.[^overlays] | Follow `prod/README.md`, "Services": promote, commit, push, create the Secrets, apply the Applications. Then start a run from the UI and check that the answer streams.[^prod-readme] |
| Run limit counts per owner, not per environment | FR-007b limits the running runs per environment.[^spec-fr-007b] control-api counts the running runs under row-level security for `app.owner_id` and locks starts per owner, so the limit applies per owner.[^run-limit-queries] Until sign-in, one fixed owner from configuration owns all runs, so per owner equals per environment.[^adr-0017] The owner decided to keep the limit per owner until sign-in.[^owner-decision-run-limit] | With the sign-in feature: count across owners (e.g. a `SECURITY DEFINER` count function and one start lock), or restate FR-007b per owner. |
| Real provider path first runs in prod | The constitution gives test an Anthropic API key.[^constitution-v3-0-1] The test broker sends the upstream to the mock model, with a random credential.[^broker-test-overlay][^test-readme] The `x-api-key` path to the provider was not tested live.[^research-r4] So a fault in that path (header, upstream URL, key) shows first in prod. Recorded as a deviation in plan.md Complexity Tracking (task T191, option b).[^plan-test-credential] | Revisit before the first prod deploy: an opt-in live check in test (one short run through `api.anthropic.com` with the test API key, outside the default e2e path).[^plan-test-credential] |
| No telemetry backend | The collector prints telemetry with a debug exporter. There is no backend and no retention.[^adr-0013] | Choose a backend in a later decision. |
| Formal verification not built | ADR-0016 decides Verus for security-critical Rust functions. No crate has Verus configuration yet.[^adr-0016] | Opt in the first crate when the owner approves ADR-0016. |

[^arc42-section-11]: arc42 template (EN), section 11: Risks and Technical Debts
[^agent-sdk-overview]: Claude Agent SDK overview
[^constitution-v3-0-1]: Project constitution v3.0.1
[^twelve-factor-x]: The Twelve-Factor App: X. Dev/prod parity
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
[^owner-decisions]: Owner decisions (session notes)
[^temporal-persistence]: Temporal docs: Persistence
[^versions]: Version pins of the platform and their check
[^overlays]: Service overlays (image pins)
[^argocd-apps]: ArgoCD Applications of the platform
[^network-policies]: Base network policies (DNS decision)
[^access-rules]: Access rules for control-api and ui (no TLS)
[^spec]: Feature specification: Tracer Bullet (FR-017)
[^adr-0013]: ADR-0013: Telemetry export and OpenTelemetry Collector
[^adr-0016]: ADR-0016: Verus for formal verification of security-critical Rust logic
[^evals]: Evals: budgets per environment, gate, CI gate on test
[^test-readme]: Test environment: services, reference result, open items
[^prod-readme]: Prod environment: services steps and open items
[^promote]: Prod promotion gated by the evals-test job, and the prod service Applications
[^spec-fr-007b]: Feature specification: Tracer Bullet (FR-007b, run limit per environment)
[^run-limit-queries]: control-api queries: count running runs, start lock
[^owner-decision-run-limit]: Owner decision: keep the run limit per owner until sign-in
[^adr-0017]: ADR-0017: Data ownership, row-level security, and column-level security
[^dev-readme]: Dev environment: services and end-to-end records
[^plan-test-credential]: Implementation plan: deviation of the test credential (task T191)
[^broker-test-overlay]: credential-broker test overlay (upstream: mock model)
[^research-r4]: Research R4: credential delegation (API-key path not tested live)
[^adr-0019]: ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed
[^worker-main]: agent-runtime worker entry point; worker shutdown on a missing Temporal namespace
