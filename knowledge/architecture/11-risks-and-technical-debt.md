---
type: Architecture Section
title: "11. Risks and Technical Debts"
description: "arc42 section 11: identified technical risks and technical debts, ordered by priority."
tags: [arc42, architecture, arc42-section-11]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T08:45:00Z" }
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
    resource: "repository directories services/*/deploy/overlays/ and apps/ui/deploy/overlays/ at commit 35623a2 (outside the bundle)"
    title: "Service overlays (image pins)"
  - id: ci
    resource: "repository file .github/workflows/ci.yml at commit 35623a2 (outside the bundle)"
    title: "CI workflow (image job, evals job)"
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
    resource: "repository file tools/evals/README.md at commit 35623a2 (outside the bundle)"
    title: "Evals: budget measurements"
---

This section lists the known technical risks and technical debts of the framework, ordered by
priority, with the measure for each one.[^arc42-section-11]

## Risks

The project owner set the priority of risks 1 to 4: 1 is the highest.[^owner-decisions]

| Priority | Risk | Detail | Measure |
| --- | --- | --- | --- |
| 1 | Provider terms for subscription credentials | Anthropic states that, unless previously approved, third-party developers may not offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.[^agent-sdk-overview] The broker stores and forwards the dev subscription token. | Subscription credentials only in dev, for the developer's own use; test and prod reject them.[^constitution-v3-0-1] The owner accepts the risk for dev only ([ADR-0002](decisions/adr-0002-credentials-per-environment.md)).[^owner-decisions] |
| 2 | Dev environment parity | Twelve-Factor factor X asks for the same type and version of backing services in all environments.[^twelve-factor-x] | Mitigated: dev runs a full Temporal service ([ADR-0010](decisions/adr-0010-local-temporal-in-containers.md)). Pins: PostgreSQL 16.6 in `base/kustomization.yaml`; Temporal chart 1.9.0 (server 1.32.3) in `dev/versions.env`; `check-pins.sh` checks test and prod against them.[^versions] |
| 3 | Unspecified implementation detail | Implementation rules moved out of the constitution are not in force until specs cover them.[^constitution-extract] | Each later spec takes over the rules it needs. |
| 4 | Visibility volume in prod | Temporal recommends Elasticsearch or OpenSearch as the visibility store for high-volume production.[^temporal-persistence] | Planned fallback: OpenSearch, triggered by the budget evals ([ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md)).[^owner-decisions] |
| 5 | DNS from the sandbox | A sandbox may query CoreDNS, so it can resolve the broker name. DNS queries can leak data.[^network-policies] | Inject the broker address through `hostAliases` and delete the `sandbox-dns` rule.[^network-policies] |
| 6 | No sign-in and no TLS | The tracer bullet serves one user without sign-in. Network rules are the only access control, and traffic is plain HTTP.[^spec][^access-rules] | Add sign-in and TLS in a later feature.[^access-rules] |

**Assumption:** the order of risks 5 and 6 is not set by the owner.

## Technical Debts

The owner has not set the order of the debts. They are listed by their effect on the path dev → test → prod.

| Debt | Detail | Measure |
| --- | --- | --- |
| Services not deployed in test and prod | CI publishes images only on a push to `main`.[^ci] The overlays pin the placeholder registry `registry.invalid`.[^overlays] No ArgoCD Application exists for the services.[^argocd-apps] So SC-007 (same build in dev and test) is not shown. | Publish images, pin their digests, and add ArgoCD Applications for the services. |
| Budgets measured only in dev | The budget baseline and the latest result come from dev.[^evals] CI checks a recorded result; it does not measure.[^ci] | Measure in test after the services run there. |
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
[^ci]: CI workflow (image job, evals job)
[^argocd-apps]: ArgoCD Applications of the platform
[^network-policies]: Base network policies (DNS decision)
[^access-rules]: Access rules for control-api and ui (no TLS)
[^spec]: Feature specification: Tracer Bullet (FR-017)
[^adr-0013]: ADR-0013: Telemetry export and OpenTelemetry Collector
[^adr-0016]: ADR-0016: Verus for formal verification of security-critical Rust logic
[^evals]: Evals: budget measurements
