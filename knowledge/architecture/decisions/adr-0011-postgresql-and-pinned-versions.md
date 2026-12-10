---
type: Architecture Decision
title: "ADR-0011: PostgreSQL backing services and pinned versions for Temporal"
description: "Temporal uses PostgreSQL for persistence and visibility in all environments, with exact versions pinned in one configuration file."
tags: [adr, temporal, postgresql, environments, twelve-factor]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:45:53Z" }
sources:
  - id: owner-decisions
    resource: "project owner, Claude Code session of 2026-12-08, after the first documentation commit: approved PostgreSQL, the pins v1.32.3 and 16.6, and the OpenSearch fallback; not stored in the repository"
    title: "Owner decision 2026-12-08: PostgreSQL, pinned versions, OpenSearch fallback"
  - id: temporal-persistence
    resource: "https://docs.temporal.io/temporal-service/persistence"
    title: "Temporal docs Persistence: supported stores, tested PostgreSQL versions up to 16.6"
    last_modified: "2026-12-02"
  - id: temporal-visibility
    resource: "https://docs.temporal.io/self-hosted-guide/visibility"
    title: "Temporal docs Visibility: advanced visibility on PostgreSQL v12+ and Server v1.20+"
    last_modified: "2026-12-02"
  - id: opensearch-license
    resource: "https://github.com/opensearch-project/OpenSearch/blob/764884f785236ee021997525a0d1a0879a64bc26/LICENSE.txt"
    title: "OpenSearch LICENSE.txt: Apache License 2.0"
    last_modified: "2021-03-22T14:25:46Z"
  - id: temporal-release
    resource: "https://github.com/temporalio/temporal/releases/tag/v1.32.3"
    title: "Temporal Server v1.32.3 release notes: latest stable; Worker Versioning APIs removal planned"
    last_modified: "2026-12-07T22:36:35Z"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: ADR-0010 to ADR-0015 accepted; not stored in the repository"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-08 and 2026-12-11: ADR-0011 added as draft, then accepted"
---

# PostgreSQL backing services and pinned versions for Temporal

Temporal uses PostgreSQL for persistence and visibility in all environments, with exact versions
pinned in one configuration file.

**Status:** accepted · **Date:** 2026-12-11 (proposed 2026-12-08) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

[ADR-0010](adr-0010-local-temporal-in-containers.md) requires the same Temporal version and the
same type and version of backing services in dev, test, and prod. It did not
define them.

Temporal supports Cassandra, PostgreSQL, and MySQL for persistence. The tested PostgreSQL versions
are 13.18, 14.15, 15.10, and 16.6. SQLite is for development and testing only.
[^temporal-persistence] Advanced visibility, including custom search attributes, runs on
PostgreSQL v12 and later with Temporal Server v1.20 and later.[^temporal-visibility] A small
deployment can keep visibility in the same PostgreSQL server as its other data.
[^temporal-persistence]

## Considered Options

* PostgreSQL for persistence and visibility, with pinned versions
* Cassandra
* Elasticsearch or OpenSearch as the visibility store

## Decision Outcome

Chosen option: "PostgreSQL for persistence and visibility, with pinned versions", because one
database engine in each environment keeps the CPU and memory cost of dev containers low.
The project owner approved these options.[^owner-decisions]

* **Backing services:** PostgreSQL for Temporal persistence and visibility, in dev, test, and
  prod. No Cassandra and no Elasticsearch.
* **Version policy:** exact versions are pinned: the Temporal Server version and the PostgreSQL
  version. The pins are values in one versioned configuration file. Dev containers, test, and
  prod read the same file.
* **Upgrades:** an upgrade is a change to the pins. It flows dev → test → prod.

The pin values are in [Pinned Versions](#pinned-versions).

### Consequences

* Good, because one database engine in each environment keeps the CPU and memory cost of dev
  containers low.
* Neutral, because the pinned Temporal Server version must be v1.20 or later for advanced
  visibility on PostgreSQL.[^temporal-visibility]
* Neutral, because the pinned PostgreSQL version should be one of the versions that Temporal
  tests.[^temporal-persistence]
* Bad, because Temporal recommends Elasticsearch or OpenSearch as the visibility store for
  high-volume production.[^temporal-persistence] Elasticsearch and OpenSearch are both JVM search
  engines; neither is chosen for a lower footprint.

## More Information

### Pinned Versions

| Component | Pinned version | Reason |
| --- | --- | --- |
| Temporal Server | v1.32.3 | Latest stable release on 2026-12-08.[^temporal-release] It is above v1.20 (advanced visibility on PostgreSQL) and v1.30.1 (OpenSearch fallback).[^temporal-visibility] |
| PostgreSQL | 16.6 | Highest PostgreSQL version that Temporal lists as tested.[^temporal-persistence] |

The project owner asked to set these values.[^owner-decisions]

Notes:

* v1.32 is the final Temporal release with the deprecated Worker Versioning APIs; removal is
  planned for v1.33. Code uses only the current Worker Deployment APIs.[^temporal-release]
* PostgreSQL 16.6 is an older patch release of PostgreSQL 16. A later 16.x patch is not on the
  Temporal tested list. A move to a later patch is a pin change that flows dev → test → prod.
* The configuration file that holds the pins does not exist yet. A spec creates it.

### Planned Fallback

* **Trigger:** the budget evals show that PostgreSQL visibility fails its budget at prod volume.
* **Fallback:** OpenSearch as the visibility store, chosen for its Apache-2.0 license.
  [^opensearch-license] It needs Temporal Server v1.30.1 or later.[^temporal-visibility]
* **Parity:** dev, test, and prod switch together.
* **Record:** a new ADR supersedes this one when the trigger occurs.

The project owner approved this fallback.[^owner-decisions]

[^owner-decisions]: Owner decision 2026-12-08: PostgreSQL, pinned versions, OpenSearch fallback
[^temporal-persistence]: Temporal docs Persistence: supported stores, tested PostgreSQL versions up to 16.6
[^temporal-visibility]: Temporal docs Visibility: advanced visibility on PostgreSQL v12+ and Server v1.20+
[^opensearch-license]: OpenSearch LICENSE.txt: Apache License 2.0
[^temporal-release]: Temporal Server v1.32.3 release notes: latest stable; Worker Versioning APIs removal planned
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^adr-log]: Bundle log 2026-12-08 and 2026-12-11: ADR-0011 added as draft, then accepted
