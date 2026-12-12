---
type: Architecture Section
title: "11. Risks and Technical Debts"
description: "arc42 section 11: identified technical risks and technical debts, ordered by priority."
tags: [arc42, architecture, arc42-section-11]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-12T03:00:00Z" }
sources:
  - id: t095-sweeper
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/002-after-merge/services/credential-broker"
    title: "Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, plan.md Complexity Tracking; owner decision 2026-12-12 \"add a sweeper\""
  - id: agent-sdk-overview
    resource: https://code.claude.com/docs/en/agent-sdk/overview
    title: "Agent SDK overview: third parties may not offer claude.ai login or rate limits"
  - id: constitution-extract
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/specs/_backlog/constitution-extract.md?plain=1#L1-L7"
    title: "constitution-extract.md header: extracted rules of draft v2.1.0 are not in force"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: owner-decisions
    resource: "Project owner, Claude Code session of 2026-12-08, after the first documentation commit: priority of risks 1 to 4; accept the subscription risk for dev only; OpenSearch fallback triggered by the budget evals (not stored in the repository)"
    title: "Owner decisions 2026-12-08: risk priorities 1-4, dev subscription risk, OpenSearch fallback"
  - id: overlays
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/33f1dcc79590f7c49393486b2153da033ce7bd01
    title: "services/*/deploy/overlays/prod and apps/ui/deploy/overlays/prod: placeholder registry.invalid"
  - id: network-policies
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/deploy/environments/base/network/network-policies.yaml#L28-L30"
    title: "network-policies.yaml DNS decision: sandbox-dns rule may leak data; fix with hostAliases"
    last_modified: "2026-12-09T04:17:41+02:00"
  - id: access-rules
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/deploy/environments
    title: "test/network/access.yaml and prod/network/access.yaml: no TLS; TLS with the sign-in feature"
    last_modified: "2026-12-10T03:13:05+02:00"
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: debug exporter only, no telemetry backend"
  - id: adr-0021
    resource: /architecture/decisions/adr-0021-formal-verification.md
    title: "ADR-0021 (accepted): formal verification; quint-connect 0.1.x risk; trusted platform guarantees; state on 2026-12-11"
  - id: verify-readme
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/tools/verification/README.md"
    title: "tools/verification README at 37a281c: reductions (1 run, random search at 3 runs, liveness without chunks), memchr stub, blocked Kani checks"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: bounds
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/tools/verification/bounds.yaml"
    title: "bounds.yaml at 37a281c: Kani run id and header bounds lowered 16 to 8 bytes, with measured times"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: verify-readme-current
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/6c0a3c055f63bd5a3d72037dea5bf9108f1ecc4f/tools/verification/README.md"
    title: "tools/verification README at 6c0a3c0: conformance (User Story 2), history checker, verify:runtime, weekly run, prod gate, dev results, coverage state of 2026-12-12"
    last_modified: "2026-12-12T01:05:31+02:00"
  - id: plan-deviations
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/ddcabccf414d0dd66c42b5807eccf8c946bd1849/specs/002-formal-verification/plan.md?plain=1#L175-L176"
    title: "spec 002 plan.md Complexity Tracking at ddcabcc: FR-012a amended (proof at 1 run), P-AUDIT-03 runtime monitor; owner decisions 2026-12-12"
    last_modified: "2026-12-12T01:10:40+02:00"
  - id: convergence-tasks
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/a076f05f64232f35bdc914d4133f1d90e71f144a/specs/002-formal-verification/tasks.md?plain=1#L301-L321"
    title: "spec 002 tasks.md Phase 10 at a076f05: T095 (P-AUDIT-03 broker step or amendment), T096 (information-flow follow-up), T115 (test runtime level)"
    last_modified: "2026-12-12T02:12:35+02:00"
  - id: test-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/test/README.md
    title: "test README.md: undeployed, redeploy steps; services via ArgoCD; mock-model upstream, random key"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: prod-readme
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/d08a30f9a4b467f52f579f66cf689b2c93ef862e/deploy/environments/prod/README.md
    title: "prod README.md: move or undeploy dev first; Services steps (promote, Secrets, Applications)"
    last_modified: "2026-12-10T21:49:32+02:00"
  - id: run-limit-queries
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/b7ed6a46e7a7c3eb11fe69c41bffa916787ec2d7/services/control-api/queries/runs
    title: "queries/runs count_running.sql and lock_starts.sql: count under RLS, lock per owner"
    last_modified: "2026-12-09T12:26:38+02:00"
  - id: owner-decision-run-limit
    resource: "Project owner, Claude Code session of 2026-12-10, relayed to the agent that wrote this change: keep the run limit per owner until sign-in (not stored in the repository)"
    title: "Owner decision 2026-12-10: keep the run limit per owner until sign-in"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: one fixed owner from configuration until sign-in"
  - id: plan-test-credential
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/1b3c9d599ba98b8aadc6bb06147264a59d74d67b/specs/001-tracer-bullet/plan.md?plain=1#L144"
    title: "plan.md Complexity Tracking: test uses mock model, not an API key (T191 option b)"
    last_modified: "2026-12-10T17:14:44+02:00"
  - id: research-r4
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/384595777df269809db2053b27c8d4ca912a20d9/specs/001-tracer-bullet/research.md?plain=1#L53"
    title: "research.md R4: x-api-key header path not tested live (T010)"
    last_modified: "2026-12-08T21:21:15+02:00"
  - id: adr-0019
    resource: /architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md
    title: "ADR-0019: only dev runs, on k3s-apps; test and prod undeployed since 2026-12-10"
  - id: worker-main
    resource: https://github.com/Scrollout/temporal-agent-framework/commit/cd53bb8b6d6fa50407bca0b1e69a1575e383fe0c
    title: "commit cd53bb8 (T208): worker waits ~30 s for namespace, exits 1; fault of 9bb01e5 seen in k3s-apps log"
    last_modified: "2026-12-10T22:17:21+02:00"
---

This section lists the known technical risks and technical debts of the framework, ordered by
priority, with the measure for each one.

## Risks

The project owner set the priority of risks 1 to 4: 1 is the highest.[^owner-decisions]

| Priority | Risk | Detail | Measure |
| --- | --- | --- | --- |
| 1 | Provider terms for subscription credentials | Anthropic states that, unless previously approved, third-party developers may not offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.[^agent-sdk-overview] The broker stores and forwards the dev subscription token. | Subscription credentials only in dev, for the developer's own use; test and prod reject them ([Architecture Constraints](02-architecture-constraints.md)). The owner accepts the risk for dev only ([ADR-0002](decisions/adr-0002-credentials-per-environment.md)). |
| 2 | Dev environment parity | Twelve-Factor factor X asks for the same type and version of backing services in all environments. | Mitigated: dev runs a full Temporal service ([ADR-0010](decisions/adr-0010-local-temporal-in-containers.md)). Pins: PostgreSQL 16.6 in `base/kustomization.yaml`; Temporal chart 1.9.0 (server 1.32.3) in `dev/versions.env`; `check-pins.sh` checks the dev, test, and prod Applications against them ([Deployment View](07-deployment-view.md)). |
| 3 | Unspecified implementation detail | Implementation rules moved out of the constitution are not in force until specs cover them.[^constitution-extract] | Each later spec takes over the rules it needs. |
| 4 | Visibility volume in prod | Temporal recommends Elasticsearch or OpenSearch as the visibility store for high-volume production. | Planned fallback: OpenSearch, triggered by the budget evals ([ADR-0011](decisions/adr-0011-postgresql-and-pinned-versions.md)). |
| 5 | DNS from the sandbox | A sandbox may query CoreDNS, so it can resolve the broker name. DNS queries can leak data.[^network-policies] | Inject the broker address through `hostAliases` and delete the `sandbox-dns` rule.[^network-policies] |
| 6 | No sign-in and no TLS | The tracer bullet serves one user without sign-in ([Introduction and Goals](01-introduction-and-goals.md)). Network rules are the only access control, and traffic is plain HTTP.[^access-rules] | Add sign-in and TLS in a later feature.[^access-rules] |
| 7 | Bounds hide a defect | A formal check proves a property only within its bounds and reductions. Per-run properties are checked with 1 run. Protocol safety at 3 runs is a random simulation of 2,000 traces, not a proof; the exhaustive search covers 1 run. Liveness is checked with 1 run and no output chunks.[^verify-readme] The Kani bounds of the run id and header rules are 8 bytes, lowered from 16.[^bounds] | Each bound has a recorded reason; the weekly run doubles the bounds; each property has a seeded defect that its check must find ([ADR-0021](decisions/adr-0021-formal-verification.md)).[^adr-0021] |
| 8 | Trusted assumptions in the models | The models trust the documented guarantees of Temporal, PostgreSQL, and Kubernetes, weak fairness on the system steps, and scaled-down retry constants. The Kani harnesses may replace `memchr` with a plain loop.[^verify-readme] | Each model header lists its assumptions with links; a harness proves that the `memchr` stub and the original agree. Runtime checks in dev and test watch for platform drift.[^verify-readme][^adr-0021] |
| 9 | `quint-connect` 0.1.x API changes | The conformance drivers depend on the `quint-connect` crate at 0.1.x; its API can change.[^adr-0021] | Pinned in `ci.yml`. Fallback: a small driver on the `itf` crate that reads ITF JSON directly.[^adr-0021] |
| 10 | No proof for three security functions | Kani does not fit `redact`, `sanitize_reason`, and `format_token` in 4 GiB and 5 minutes. A bounded exhaustive test over a small alphabet checks them instead; it is not a proof.[^verify-readme][^adr-0021] | Property tests and weekly fuzzing of `redact` stay. Retry Kani with each new Kani release.[^adr-0021] |

**Assumption:** the order of risks 5 to 10 is not set by the owner.

## Technical Debts

The owner has not set the order of the debts. They are listed by their effect on the path dev → test → prod.

| Debt | Detail | Measure |
| --- | --- | --- |
| test and prod undeployed | Since 2026-12-10 only dev runs, on k3s-apps.[^adr-0019] The `evals-test` gate needs the test stack, so no promotion to prod can pass it, and no new SC-007 record in test is possible. dev and prod use the same namespaces on k3s-apps.[^adr-0019] | Redeploy test with the steps at the top of `test/README.md` before the next prod promotion. Move or undeploy dev before a prod deploy.[^test-readme][^prod-readme] |
| Worker stays Ready when its Temporal namespace is missing (resolved) | If agent-runtime started before the Temporal namespace existed, its worker stopped, but the process kept running and the pod stayed Ready. Runs then never started.[^worker-main] | Resolved by task T208 (CI run `48641910108`, on dev since commit `99e510d`): the worker waits about 30 s for the namespace, and exits 1 if it is still missing or if the worker stops without a shutdown signal; the kubelet restarts it.[^worker-main] |
| Services not deployed in prod | test runs the services through ArgoCD with the CI digests ([Deployment View](07-deployment-view.md)). The prod path exists in the repository: `tools/promote.sh prod` copies the test digests only after a passed `evals-gate-test` job, and `prod/argocd-services.yaml` holds the service Applications. Nothing is applied: the prod overlays still pin the placeholder registry `registry.invalid`.[^overlays] | Follow `prod/README.md`, "Services": promote, commit, push, create the Secrets, apply the Applications. Then start a run from the UI and check that the answer streams.[^prod-readme] |
| Run limit counts per owner, not per environment | FR-007b limits the running runs per environment ([Introduction and Goals](01-introduction-and-goals.md)). control-api counts the running runs under row-level security for `app.owner_id` and locks starts per owner, so the limit applies per owner.[^run-limit-queries] Until sign-in, one fixed owner from configuration owns all runs, so per owner equals per environment.[^adr-0017] The owner decided to keep the limit per owner until sign-in.[^owner-decision-run-limit] | With the sign-in feature: count across owners (e.g. a `SECURITY DEFINER` count function and one start lock), or restate FR-007b per owner. |
| Real provider path first runs in prod | The constitution gives test an Anthropic API key ([Architecture Constraints](02-architecture-constraints.md)). The test broker sends the upstream to the mock model, with a random credential ([Deployment View](07-deployment-view.md)). The `x-api-key` path to the provider was not tested live.[^research-r4] So a fault in that path (header, upstream URL, key) shows first in prod. Recorded as a deviation in plan.md Complexity Tracking (task T191, option b).[^plan-test-credential] | Revisit before the first prod deploy: an opt-in live check in test (one short run through `api.anthropic.com` with the test API key, outside the default e2e path).[^plan-test-credential] |
| No telemetry backend | The collector prints telemetry with a debug exporter. There is no backend and no retention.[^adr-0013] | Choose a backend in a later decision. |
| Formal verification partly built | Built: the models, the Kani proofs and bounded exhaustive tests, the invariant probes, the conformance checks (User Story 2), the history checker, `verify:runtime`, the weekly full-bound run, and the prod gate on it.[^verify-readme-current] Open: the protocol properties are proved at 1 run only (FR-012a, amended).[^plan-deviations] Closed by T095: P-AUDIT-03 has a model check and a conformance check, because the broker audit sweeper now ends old `pending` audit records.[^t095-sweeper] The credential information flow (P-CRED-01, P-CRED-02) has no check; User Story 4 is deferred. `verify:runtime` has not run in test, because test is undeployed.[^verify-readme-current] | Add the information-flow check in a later feature. Run `verify:runtime` in test after its redeploy.[^convergence-tasks] |

[^agent-sdk-overview]: Agent SDK overview: third parties may not offer claude.ai login or rate limits
[^constitution-extract]: constitution-extract.md header: extracted rules of draft v2.1.0 are not in force
[^owner-decisions]: Owner decisions 2026-12-08: risk priorities 1-4, dev subscription risk, OpenSearch fallback
[^overlays]: services/*/deploy/overlays/prod and apps/ui/deploy/overlays/prod: placeholder registry.invalid
[^network-policies]: network-policies.yaml DNS decision: sandbox-dns rule may leak data; fix with hostAliases
[^access-rules]: test/network/access.yaml and prod/network/access.yaml: no TLS; TLS with the sign-in feature
[^adr-0013]: ADR-0013: debug exporter only, no telemetry backend
[^adr-0021]: ADR-0021 (accepted): formal verification; quint-connect 0.1.x risk; trusted platform guarantees; state on 2026-12-11
[^verify-readme]: tools/verification README at 37a281c: reductions (1 run, random search at 3 runs, liveness without chunks), memchr stub, blocked Kani checks
[^bounds]: bounds.yaml at 37a281c: Kani run id and header bounds lowered 16 to 8 bytes, with measured times
[^verify-readme-current]: tools/verification README at 6c0a3c0: conformance (User Story 2), history checker, verify:runtime, weekly run, prod gate, dev results, coverage state of 2026-12-12
[^convergence-tasks]: spec 002 tasks.md Phase 10 at a076f05: T095 (P-AUDIT-03 broker step or amendment), T096 (information-flow follow-up), T115 (test runtime level)
[^plan-deviations]: spec 002 plan.md Complexity Tracking at ddcabcc: FR-012a amended (proof at 1 run), P-AUDIT-03 runtime monitor; owner decisions 2026-12-12
[^t095-sweeper]: Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, plan.md Complexity Tracking; owner decision 2026-12-12 "add a sweeper"
[^test-readme]: test README.md: undeployed, redeploy steps; services via ArgoCD; mock-model upstream, random key
[^prod-readme]: prod README.md: move or undeploy dev first; Services steps (promote, Secrets, Applications)
[^run-limit-queries]: queries/runs count_running.sql and lock_starts.sql: count under RLS, lock per owner
[^owner-decision-run-limit]: Owner decision 2026-12-10: keep the run limit per owner until sign-in
[^adr-0017]: ADR-0017: one fixed owner from configuration until sign-in
[^plan-test-credential]: plan.md Complexity Tracking: test uses mock model, not an API key (T191 option b)
[^research-r4]: research.md R4: x-api-key header path not tested live (T010)
[^adr-0019]: ADR-0019: only dev runs, on k3s-apps; test and prod undeployed since 2026-12-10
[^worker-main]: commit cd53bb8 (T208): worker waits ~30 s for namespace, exits 1; fault of 9bb01e5 seen in k3s-apps log
