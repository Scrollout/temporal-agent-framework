# Architecture decisions

Overview: [9. Architecture Decisions](../09-architecture-decisions.md).

# Decisions

* [ADR-0001: Temporal for durable execution](adr-0001-temporal-durable-execution.md) - Agent work runs as durable executions on Temporal (temporal.io).
* [ADR-0002: Claude credential source per environment](adr-0002-credentials-per-environment.md) - dev uses the developer's own Claude subscription; test and prod use Anthropic API keys.
* [ADR-0003: Zero-knowledge credential delegation](adr-0003-zero-knowledge-credential-delegation.md) - Agents use the delegated credential but never have access to it in any form.
* [ADR-0004: Container and microVM isolation](adr-0004-container-and-microvm-isolation.md) - All agent actions run in microVMs, including Kata Containers; containers run only framework services.
* [ADR-0005: Twelve-Factor App and externalized configuration](adr-0005-twelve-factor-configuration.md) - Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded.
* [ADR-0006: Modular vertical slices](adr-0006-modular-vertical-slices.md) - The system is a set of vertical slices that can each move to their own repository.
* [ADR-0007: Spec-driven development with GitHub Spec Kit](adr-0007-spec-driven-development.md) - Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check.
* [ADR-0008: Architecture documentation in OKF with arc42](adr-0008-okf-arc42-documentation.md) - Architecture documentation is an OKF bundle structured by the arc42 template.
* [ADR-0009: Repository layout and naming](adr-0009-repository-layout-and-naming.md) - A monorepo of vertical slices under services/, with shared technical code in libs/ and API clients in apps/.
* [ADR-0010: Local full Temporal per developer in containers](adr-0010-local-temporal-in-containers.md) - Each developer runs a full Temporal service in containers on their machine, with the same type and version of backing services as test and prod.
* [ADR-0011: PostgreSQL backing services and pinned versions for Temporal](adr-0011-postgresql-and-pinned-versions.md) - Temporal uses PostgreSQL for persistence and visibility in all environments, with exact versions pinned in one configuration file.
* [ADR-0012: k3s hosting and environment mapping](adr-0012-k3s-hosting-and-environment-mapping.md) - test runs on the k3s-ci cluster, prod on the k3s-apps cluster, dev on k3s in a dedicated WSL2 distro; ArgoCD deploys test and prod; agent sandboxes use Kata runtime classes.
* [ADR-0013: Telemetry export and OpenTelemetry Collector](adr-0013-telemetry-export-and-collector.md) - Services export redacted traces, logs, and metrics over OTLP/HTTP to a pinned OpenTelemetry Collector in namespace platform that prints them with a debug exporter; there is no telemetry backend yet.
* [ADR-0014: Prompt delivery to the sandbox as an environment variable](adr-0014-prompt-delivery-as-env-var.md) - The run prompt reaches the sandbox runner as the plain environment variable RUN_PROMPT in the pod spec; there is no prompt Secret, volume, or file.
* [ADR-0015: Sandbox runner with two model backends](adr-0015-runner-backends-per-environment.md) - The sandbox runner is a TypeScript program with two backends selected by RUNNER_BACKEND: the Messages API in test and prod, and the Claude Agent SDK in dev, the only backend that works with the subscription token.
* [ADR-0016: Verus for formal verification of security-critical Rust logic](adr-0016-verus-formal-verification.md) - Pure, synchronous, security-critical Rust functions are formally verified with Verus at a pinned release; async, I/O, and framework code stay covered by tests only.
* [ADR-0017: Data ownership, row-level security, and column-level security](adr-0017-data-ownership-rls-cls.md) - Each service owns its own PostgreSQL database; inside it a migrator role owns the schema, a least-privilege runtime role uses it, row-level security on owner_id scopes runs and output per owner, and column-level grants limit writes, make audit append-only, and hide token hashes.
* [ADR-0018: Components and the scope of telemetry](adr-0018-components-and-telemetry-scope.md) - A component is a deployable framework service or the sandbox runner; the UI and the CLI are not components, and the sandbox runner meets the telemetry rule through agent-runtime, not by its own export.
* [ADR-0019: dev on k3s-apps through ArgoCD; test and prod undeployed](adr-0019-dev-on-k3s-apps-via-argocd.md) - dev moves from the WSL2 distro k3s-dev to the k3s-apps cluster, synced by ArgoCD and reachable on the LAN only; test and prod are undeployed but stay in the repository; this supersedes the dev part of ADR-0012.
* [ADR-0020: Renovate and OSV-Scanner for dependency updates and vulnerability checks](adr-0020-renovate-and-osv-scanner.md) - Self-hosted Renovate opens grouped update pull requests; OSV-Scanner checks all lockfiles in task checks and fails CI on a known vulnerability; both replace Dependabot as the primary signal.
