# Directory Update Log

## 2026-12-10
* **Update**: Filled [5. Building Block View](architecture/05-building-block-view.md) and [6. Runtime View](architecture/06-runtime-view.md) (start, stream, stop, worker restart) from the tracer bullet plan, contracts, data model, and code at commit 270c207 (T085).

## 2026-12-09
* **Creation**: Added draft [ADR-0018](architecture/decisions/adr-0018-components-and-telemetry-scope.md) (components and the scope of telemetry) from constitution v3.0.1, FR-016, and the agent-runtime sandbox activity; updated [1](architecture/01-introduction-and-goals.md), [8](architecture/08-crosscutting-concepts.md), [9](architecture/09-architecture-decisions.md), [12](architecture/12-glossary.md), and [ADR-0013](architecture/decisions/adr-0013-telemetry-export-and-collector.md).
* **Creation**: Added draft [ADR-0017](architecture/decisions/adr-0017-data-ownership-rls-cls.md) (data ownership, row-level security, and column-level security) from research R10, the data model, and the migrations; updated [8](architecture/08-crosscutting-concepts.md), [9](architecture/09-architecture-decisions.md), and [12](architecture/12-glossary.md).
* **Creation**: Added draft [ADR-0016](architecture/decisions/adr-0016-verus-formal-verification.md) (Verus for formal verification of security-critical Rust logic) from Verus documentation and release `0.2026.12.06.d8ac11a`; updated [8](architecture/08-crosscutting-concepts.md), [9](architecture/09-architecture-decisions.md), and [12](architecture/12-glossary.md).
* **Creation**: Added draft [ADR-0013](architecture/decisions/adr-0013-telemetry-export-and-collector.md) (telemetry export and OpenTelemetry Collector), [ADR-0014](architecture/decisions/adr-0014-prompt-delivery-as-env-var.md) (prompt delivery as `RUN_PROMPT`), and [ADR-0015](architecture/decisions/adr-0015-runner-backends-per-environment.md) (runner backends) from research R3, R4, R14, and R15; updated [9](architecture/09-architecture-decisions.md).
* **Update**: Added the telemetry export and collector summary to Observability in [8](architecture/08-crosscutting-concepts.md).

## 2026-12-08
* **Update**: Recorded the kernel 7.0.0-38 pin on both nodes (AppArmor signal denial on 7.0.0-42) in [ADR-0012](architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md).
* **Update**: Recorded that ArgoCD on k3s-apps has k3s-ci registered in [ADR-0012](architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md).
* **Update**: Recorded the T010 result (subscription token through a proxy works) and the owner's acceptance of the terms risk for dev in [ADR-0002](architecture/decisions/adr-0002-credentials-per-environment.md) and risk 1 in [11](architecture/11-risks-and-technical-debt.md).
* **Update**: dev runs k3s in a dedicated WSL2 distro, not k3d (Kata in k3d failed in task T009), in [ADR-0012](architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md); updated [7](architecture/07-deployment-view.md).
* **Update**: Recorded the Kata install and test on both clusters in [ADR-0012](architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md).
* **Creation**: Added draft [ADR-0012](architecture/decisions/adr-0012-k3s-hosting-and-environment-mapping.md) (k3s hosting and environment mapping); updated [7](architecture/07-deployment-view.md).
* **Update**: Pinned Temporal Server v1.32.3 and PostgreSQL 16.6 in [ADR-0011](architecture/decisions/adr-0011-postgresql-and-pinned-versions.md); updated [7](architecture/07-deployment-view.md) and [11](architecture/11-risks-and-technical-debt.md).
* **Update**: Filled [7. Deployment View](architecture/07-deployment-view.md) from the constitution and ADR-0002, ADR-0004, ADR-0009, ADR-0010, and ADR-0011.
* **Update**: The project owner approved [ADR-0009](architecture/decisions/adr-0009-repository-layout-and-naming.md); removed its draft status.
* **Update**: Added risk 4 (visibility volume in prod) to [11](architecture/11-risks-and-technical-debt.md).
* **Update**: Added OpenSearch as the planned visibility fallback to [ADR-0011](architecture/decisions/adr-0011-postgresql-and-pinned-versions.md).
* **Creation**: Added draft [ADR-0011](architecture/decisions/adr-0011-postgresql-and-pinned-versions.md) (PostgreSQL and pinned versions for Temporal); updated [ADR-0010](architecture/decisions/adr-0010-local-temporal-in-containers.md) and risk 2 in [11](architecture/11-risks-and-technical-debt.md).
* **Creation**: Added draft [ADR-0010](architecture/decisions/adr-0010-local-temporal-in-containers.md) (local full Temporal per developer in containers) and marked risk 2 in [11](architecture/11-risks-and-technical-debt.md) as mitigated.
* **Update**: Recorded in [10](architecture/10-quality-requirements.md) that budget numbers come from evals scored against a rubric.
* **Update**: Set the bundle description in [index](index.md). Added the technical context to [3](architecture/03-context-and-scope.md), budgets and quality scenarios to [10](architecture/10-quality-requirements.md), and risk priority to [11](architecture/11-risks-and-technical-debt.md). Recorded that all agent work runs in microVMs in [ADR-0004](architecture/decisions/adr-0004-container-and-microvm-isolation.md) and [4](architecture/04-solution-strategy.md).
* **Creation**: Added draft [ADR-0009](architecture/decisions/adr-0009-repository-layout-and-naming.md) (repository layout and naming).
* **Update**: Filled arc42 sections [1](architecture/01-introduction-and-goals.md), [2](architecture/02-architecture-constraints.md), [3](architecture/03-context-and-scope.md), [4](architecture/04-solution-strategy.md), [8](architecture/08-crosscutting-concepts.md), [9](architecture/09-architecture-decisions.md), [10](architecture/10-quality-requirements.md), [11](architecture/11-risks-and-technical-debt.md), and [12](architecture/12-glossary.md) from the project constitution v3.0.0 and the owner requirements.
* **Creation**: Added eight draft [architecture decisions](architecture/decisions/index.md) (ADR-0001 to ADR-0008).
* **Creation**: Scaffolded the arc42 structure in [architecture](architecture/index.md): 12 draft section concepts (from the arc42 EN template) and an empty [decisions](architecture/decisions/index.md) directory.
* **Initialization**: Created the bundle root with `index.md` (OKF v0.3) and this log.
