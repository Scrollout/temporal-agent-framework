---
type: Architecture Decision
title: "ADR-0011: PostgreSQL backing services and pinned versions for Temporal"
description: "Temporal uses PostgreSQL for persistence and visibility in all environments, with exact versions pinned in one configuration file."
tags: [adr, temporal, postgresql, environments, twelve-factor]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:44:55Z" }
sources:
  - id: owner-decisions
    resource: "decisions stated by the project owner in the Claude Code session of 2026-12-08, after the first documentation commit (not stored in the repository)"
    title: "Owner decisions (session notes)"
  - id: temporal-persistence
    resource: "https://docs.temporal.io/temporal-service/persistence"
    title: "Temporal docs: Persistence"
    last_modified: "2026-12-02"
  - id: temporal-visibility
    resource: "https://docs.temporal.io/self-hosted-guide/visibility"
    title: "Temporal docs: Self-hosted Visibility"
    last_modified: "2026-12-02"
  - id: twelve-factor-x
    resource: "https://12factor.net/dev-prod-parity"
    title: "The Twelve-Factor App: X. Dev/prod parity"
  - id: opensearch-license
    resource: "https://github.com/opensearch-project/OpenSearch/blob/main/LICENSE.txt"
    title: "OpenSearch license (Apache-2.0)"
---

Temporal uses PostgreSQL for persistence and visibility in all environments, with exact versions
pinned in one configuration file.

## Context

[ADR-0010](adr-0010-local-temporal-in-containers.md) requires the same Temporal version and the
same type and version of backing services in dev, test, and prod.[^twelve-factor-x] It did not
define them.

Temporal supports Cassandra, PostgreSQL, and MySQL for persistence. The tested PostgreSQL versions
are 13.18, 14.15, 15.10, and 16.6. SQLite is for development and testing only.
[^temporal-persistence] Advanced visibility, including custom search attributes, runs on
PostgreSQL v12 and later with Temporal Server v1.20 and later.[^temporal-visibility] A small
deployment can keep visibility in the same PostgreSQL server as its other data.
[^temporal-persistence]

## Decision

* **Backing services:** PostgreSQL for Temporal persistence and visibility, in dev, test, and
  prod. No Cassandra and no Elasticsearch.
* **Version policy:** exact versions are pinned: the Temporal Server version and the PostgreSQL
  version. The pins are values in one versioned configuration file. Dev containers, test, and
  prod read the same file.
* **Upgrades:** an upgrade is a change to the pins. It flows dev → test → prod.

The project owner approved these options.[^owner-decisions]

## Consequences

* One database engine in each environment keeps the CPU and memory cost of dev containers low.
* The pinned Temporal Server version must be v1.20 or later for advanced visibility on
  PostgreSQL.[^temporal-visibility]
* The pinned PostgreSQL version should be one of the versions that Temporal tests.
  [^temporal-persistence]
* Temporal recommends Elasticsearch or OpenSearch as the visibility store for high-volume
  production.[^temporal-persistence] Elasticsearch and OpenSearch are both JVM search
  engines; neither is chosen for a lower footprint.

## Planned Fallback

* **Trigger:** the budget evals show that PostgreSQL visibility fails its budget at prod volume.
* **Fallback:** OpenSearch as the visibility store, chosen for its Apache-2.0 license.
  [^opensearch-license] It needs Temporal Server v1.30.1 or later.[^temporal-visibility]
* **Parity:** dev, test, and prod switch together.
* **Record:** a new ADR supersedes this one when the trigger occurs.

The project owner approved this fallback.[^owner-decisions]
* The pin values are not chosen yet. A spec sets them.

[^owner-decisions]: Owner decisions (session notes)
[^temporal-persistence]: Temporal docs: Persistence
[^temporal-visibility]: Temporal docs: Self-hosted Visibility
[^twelve-factor-x]: The Twelve-Factor App: X. Dev/prod parity
[^opensearch-license]: OpenSearch license (Apache-2.0)
