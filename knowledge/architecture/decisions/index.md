# Architecture decisions

Overview: [9. Architecture Decisions](../09-architecture-decisions.md).

# Decisions

* [ADR-0001: Temporal for durable execution](adr-0001-temporal-durable-execution.md) - Agent work runs as durable executions on Temporal (temporal.io).
* [ADR-0002: Claude credential source per environment](adr-0002-credentials-per-environment.md) - dev uses the developer's own Claude subscription; test and prod use Anthropic API keys.
* [ADR-0003: Zero-knowledge credential delegation](adr-0003-zero-knowledge-credential-delegation.md) - Agents use the delegated credential but never have access to it in any form.
* [ADR-0004: Container and microVM isolation](adr-0004-container-and-microvm-isolation.md) - Agent actions run in containers or microVMs, including Kata Containers.
* [ADR-0005: Twelve-Factor App and externalized configuration](adr-0005-twelve-factor-configuration.md) - Each deployable service satisfies all twelve factors; nothing environment-specific is hardcoded.
* [ADR-0006: Modular vertical slices](adr-0006-modular-vertical-slices.md) - The system is a set of vertical slices that can each move to their own repository.
* [ADR-0007: Spec-driven development with GitHub Spec Kit](adr-0007-spec-driven-development.md) - Each feature follows the GitHub Spec Kit workflow and passes the Constitution Check.
* [ADR-0008: Architecture documentation in OKF with arc42](adr-0008-okf-arc42-documentation.md) - Architecture documentation is an OKF bundle structured by the arc42 template.
