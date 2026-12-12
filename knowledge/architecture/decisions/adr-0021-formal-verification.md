---
type: Architecture Decision
title: "ADR-0021: Formal verification with Quint models, model-based conformance, Kani proofs, and environment levels"
description: "Quint models checked with TLC prove the run lifecycle and run-token protocol at stated bounds, model-based tests link the models to the code, Kani proves small Rust functions with bounded exhaustive tests where Kani does not fit, and each environment runs runtime checks scaled to its role; this supersedes ADR-0016."
tags: [adr, verification, quint, tlc, kani, conformance, security, testing]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-12T03:00:00Z" }
sources:
  - id: spec
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/581b302f8230f025fce7194e6446b4505f2407fe/specs/002-formal-verification/spec.md"
    title: "spec 002: user stories 1-4, FR-001 to FR-023, SC-001 to SC-008, Assumptions incl. threat model and accepted disclosure"
    last_modified: "2026-12-11T16:20:36+02:00"
  - id: research
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/581b302f8230f025fce7194e6446b4505f2407fe/specs/002-formal-verification/research.md"
    title: "spec 002 research.md R1-R10: Quint, quint-connect risk, Kani not Verus, mutants, slice models, environment levels, ADR-0021"
    last_modified: "2026-12-11T16:18:13+02:00"
  - id: plan
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/581b302f8230f025fce7194e6446b4505f2407fe/specs/002-formal-verification/plan.md"
    title: "spec 002 plan.md: confirmed owner decisions of 2026-12-11 (Kani replaces Verus, probes, offline prod gate), Complexity Tracking"
    last_modified: "2026-12-11T16:13:33+02:00"
  - id: verify-readme
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/tools/verification/README.md"
    title: "tools/verification README at 37a281c: TLC through Quint, reductions, random search not a proof, memory budget, blocked Kani checks, levels table"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: bounds
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/tools/verification/bounds.yaml"
    title: "bounds.yaml at 37a281c: profiles pr and full, Kani bounds lowered to 8 bytes, measured times and peak memory"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: ci-pins
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/.github/workflows/ci.yml#L60-L79"
    title: "ci.yml at 37a281c: Quint 0.35.0, Apalache 0.62.4, JDK 21.0.13.1+2, Kani 0.68.0, cargo-mutants 27.1.0, quint-connect 0.1.2, itf 0.4.0"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: ci-verify
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/.github/workflows/ci.yml#L445-L500"
    title: "ci.yml at 37a281c: job verify; job image needs verify"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: us1-commit
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/1a427839260467caabc77a3806677d6410dcc7c8"
    title: "commit 1a42783: three component models and the protocol model, TLC at pr bounds 143 s, 19 model mutants killed, memory budget per check"
    last_modified: "2026-12-11T18:51:12+02:00"
  - id: us3-commit
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/37a281cecb2510d06bdfa912119a68084fcf92e4"
    title: "commit 37a281c: Kani proves is_sensitive_field, run id, header extraction; redact, sanitize_reason, format_token blocked in 4 GiB / 5 min"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: exhaustive
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/c81aae68f7e9306920f0895a934190c838641075"
    title: "commit c81aae6: bounded exhaustive tests replace the blocked Kani checks (exhaustive.yaml, exhaustive_check.py, spec FR-007, research R4); status bounded; CI verify split into parallel jobs"
    last_modified: "2026-12-11T21:32:10+02:00"
  - id: memory-incident
    resource: "Claude Code session of 2026-12-11, relayed to the agent that wrote this change: the WSL VM of the developer machine crashed from memory exhaustion during a model check; not stored in the repository"
    title: "Session note 2026-12-11: local VM crash from memory exhaustion led to the memory budget per check"
  - id: migration-0004
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/96ac79821509b65a499e914163e6e3991a3262af/services/control-api/migrations/0004_invariants.sql#L1-L33"
    title: "control-api migration 0004 header: invariant_violations() counts only, SECURITY DEFINER, two SELECT policies for the migrator role, exception to ADR-0017"
    last_modified: "2026-12-11T17:48:10+02:00"
  - id: migration-0005
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/services/credential-broker/migrations/0005_invariants.sql#L1-L20"
    title: "credential-broker migration 0005 header: invariant_violations() counts only, SECURITY DEFINER as table owner, no RLS on broker tables"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: ended-at-fix
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/96ac79821509b65a499e914163e6e3991a3262af"
    title: "commit 96ac798: set_final_state.sql sets ended_at = clock_timestamp(), fixing a P-CHUNK-01 probe false positive"
    last_modified: "2026-12-11T17:48:10+02:00"
  - id: adr-0016
    resource: /architecture/decisions/adr-0016-verus-formal-verification.md
    title: "ADR-0016 (proposed): Verus for pure, synchronous security-boundary Rust functions"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017 (proposed): runtime role NOBYPASSRLS, forced RLS on owner_id, SECURITY DEFINER consume_run_token"
  - id: owner-acceptance
    resource: "https://github.com/Scrollout/temporal-agent-framework/pull/2"
    title: "Pull request #2, merged by the project owner 2026-12-11T22:12:21Z (merge commit 1679825): its body asked to approve ADR-0021 and constitution 3.1.0; the merge is that approval"
    last_modified: "2026-12-11T22:12:21Z"
  - id: plan-deviations
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/ddcabccf414d0dd66c42b5807eccf8c946bd1849/specs/002-formal-verification/plan.md?plain=1#L175-L176"
    title: "spec 002 plan.md Complexity Tracking at ddcabcc: P-AUDIT-03 runtime monitor, not a formal check; FR-012a amended (proof at 1 run); owner decisions 2026-12-12"
    last_modified: "2026-12-12T01:10:40+02:00"
  - id: properties-audit
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/2d116a2a54ea67194a8f7d22c1bc4d07e0688a32/tools/verification/properties.yaml"
    title: "properties.yaml at 2d116a2: P-AUDIT-03 not_covered, check probe-credential-broker, levels dev, test, prod; seeded defect in the probe test"
    last_modified: "2026-12-12T01:03:26+02:00"
  - id: t095-sweeper
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/002-after-merge/services/credential-broker"
    title: "Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, model run_tokens.qnt (tick, sweep), plan.md Complexity Tracking; owner decision 2026-12-12 \"add a sweeper\""
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-11: ADR-0021 added as draft (proposed), then accepted; ADR-0016 superseded"
---

# Formal verification with Quint models, model-based conformance, Kani proofs, and environment levels

Quint models, checked with TLC, prove the run lifecycle and run-token protocol at stated bounds.
Model-based tests link the models to the code. Kani proves small Rust functions; bounded
exhaustive tests replace Kani where it does not fit its budget. Each environment runs runtime
checks of the same properties, scaled to its role. This supersedes
[ADR-0016](adr-0016-verus-formal-verification.md).

**Status:** accepted · **Date:** 2026-12-11 (proposed 2026-12-11) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

Tests prove that the framework works for the cases that a person wrote. Spec 002 asks for proofs
of the properties whose failure costs most: the run lifecycle, the run limit, the run token, the
credential audit, and cleanup after any failure.[^spec] Concurrency and worker restarts break
these rules in ways that tests rarely reach.[^spec]

[ADR-0016](adr-0016-verus-formal-verification.md) proposed Verus for pure, synchronous Rust
functions only.[^adr-0016] Verus needs the functions rewritten inside `verus!`, and its `str`
support is weak.[^research] It cannot check a distributed protocol with restarts and
retries.[^plan]

## Decision Drivers

* **Protocol and function properties**: protocol properties need interleavings and crashes;
  function properties need all byte inputs. No single tool does both.[^plan]
* **Link to the code**: a model that does not match the code proves nothing about the
  code.[^spec]
* **Bounded proofs are accepted**: PR bounds are 3 runs, a run limit of 2, 2 worker restarts, and
  2 retries per step; the weekly bounds double each one.[^spec]
* **Seeded defects**: each property needs at least one seeded defect that makes its check fail;
  otherwise CI blocks the merge.[^spec]
* **Budgets**: the PR checks finish in under 10 minutes, each weekly job of the full checks in under 2 hours (the weekly run is split into parallel jobs).[^spec]
* **Slices stay independent**: a slice must not depend on a file outside the slice.[^spec]
* **prod stays light**: prod runs only read-only checks; no synthetic runs, no history export,
  no model checks.[^spec]

## Considered Options

* Quint models with TLC, model-based conformance, Kani, and runtime checks per environment level
* Verus for pure functions only ([ADR-0016](adr-0016-verus-formal-verification.md))
* TLA+ with TLC only
* P language
* Stateright (a Rust model checker)
* One monolithic model at the repository root
* The same runtime checks in each environment

## Decision Outcome

Chosen option: "Quint models with TLC, model-based conformance, Kani, and runtime checks per
environment level", because protocol properties need a model checker and function properties need
all byte inputs, Quint traces can drive the real code, and Kani works on unchanged Rust
code.[^plan][^research]

### Protocol models (User Story 1)

* Quint is a typed language with TLA semantics. Its traces use the ITF JSON format.[^research]
* Each slice owns the model of its own component in `services/<slice>/verification/*.qnt`. The
  protocol model `tools/verification/protocol/run_lifecycle.qnt` imports the slice models
  read-only and connects them only through the published contracts.[^research]
* Dependency direction: `tools/verification` → slices, never the reverse.[^research]
* Engine: TLC through `quint verify --backend tlc`, run from the Apalache jar. Apalache (the Quint
  default) was bounded by a step count and too slow: run store, 3 runs, 8 steps took
  164 s.[^verify-readme]
* Each model header lists the platform assumptions, the fairness, and each scaled constant with
  its reason (FR-009).[^verify-readme]
* Reductions, each with its reason in the model header:[^verify-readme]
  * Per-run properties are checked with 1 run, because runs share no row, token, or workflow.
  * P-LIMIT-01 has its own step at the profile runs and run limit, with 2 owners.
  * Protocol safety: an exhaustive search at 1 run, and a random simulation at the profile runs.
    The simulation is not a proof: 2,000 traces of 60 steps at `pr`, 10,000 of 120 at `full`.
  * Liveness: 1 run, no output chunks, weak fairness on the system steps.
* Model mutants: one Quint module per seeded defect overrides one action. Its check must
  fail.[^verify-readme] At commit `1a42783`, 19 model mutants were killed and 14 properties were
  proved at the PR bounds.[^us1-commit]

### Conformance (User Story 2)

* `quint run --mbt` generates traces. The `quint-connect` Rust crate replays each trace against
  the real component and compares its state with the model state after each step.[^research]
* Drivers: the run store and the token SQL functions on PostgreSQL; `RunWorkflow` with scripted
  fake activities on a local Temporal test server.[^research]
* A history checker maps each committed replay history to model actions. The same checker reads
  histories exported from dev and test.[^research]
* Each run uses at least 1,000 traces per component, with a seed that reproduces it.[^spec]

### Function proofs (User Story 3)

* Kani proves Rust functions for all inputs up to a stated byte length. Harnesses are under
  `#[cfg(kani)]`, so normal builds do not change.[^research]
* Kani 0.68.0 proves `is_sensitive_field`, the run id rule, and the `x-api-key` header
  extraction. The run id and header bounds are 8 bytes, lowered from 16 with a measured
  reason.[^bounds][^us3-commit]
* `redact`, `sanitize_reason`, and `format_token` do not fit 4 GiB and 5 minutes even at a 1-byte
  input.[^us3-commit] A bounded exhaustive Rust test checks the same property for every input up
  to a stated length over a stated alphabet. The property status is `bounded`, not
  `proved`.[^exhaustive]
* The token check rule (`consume_run_token`) is SQL. The run-token model proves it, and the
  PostgreSQL conformance check links it to the code.[^research]
* Kani mutants live behind `#[cfg(kani_mutant = "<id>")]`. `task verify:release-clean` fails if a
  release binary holds a mutant name.[^research]

### Budgets and tools

* Tool pins and SHA-256 checksums are in `ci.yml`: Quint 0.35.0, Apalache 0.62.4 (its jar also
  runs TLC), JDK 21.0.13.1+2, Kani 0.68.0, cargo-mutants 27.1.0, `quint-connect` 0.1.2, `itf`
  0.4.0.[^ci-pins]
* Each check has a time budget and a memory budget. `run_check.py` sums the resident memory of
  the check session and kills it above the budget (exit 2).[^verify-readme] The JVM heap is capped
  at 3 GiB through `_JAVA_OPTIONS`.[^verify-readme] The memory budget came after the developer VM
  crashed from memory exhaustion.[^memory-incident]
* The CI job `verify` runs the PR checks; the job `image` needs it, so an image digest comes only
  from a commit with passed formal checks.[^ci-verify]

### Environment levels

Proofs are properties of a commit, not of an environment. Environments run the same artifact, so
they inherit the proofs through the chain digest → CI run → commit.[^research]

| Level | Checks |
| --- | --- |
| local, PR | All checks at the PR bounds; conformance with at least 1,000 traces.[^research] |
| weekly | All checks at the full bounds, plus code mutation (cargo-mutants). A failure blocks prod promotion.[^research] |
| dev, test | Invariant probes, dependency health, synthetic runs, and validation of exported histories. Histories stay on the runner of their environment.[^research] |
| prod | Light only: read-only invariant probes (counts per property) and dependency health. No synthetic run, no history export, no model check.[^research] |

The single source of this table is the levels table in `tools/verification/README.md`.[^verify-readme]

* A prod promotion needs a passed weekly run on `main` at most 7 days old, on the commit of the
  test digests or an ancestor. There is no bypass.[^spec]
* A probe violation in prod: the operator opens an issue and decides about a rollback. Nothing
  rolls back by itself.[^spec]
* A probe never makes a service unready. A violation is a signal, not an outage.[^research]

### Exception to ADR-0017

[ADR-0017](adr-0017-data-ownership-rls-cls.md) scopes rows per owner with forced RLS, and the
runtime role cannot bypass it.[^adr-0017] The invariant probes must count across owners, e.g.
owners above the run limit.[^research]

* Each service gets a `SECURITY DEFINER` function `invariant_violations()`. It returns one row
  per property: `(property_id, violations)`, a count only. It never returns a run id, an owner, a
  prompt, or a token hash.[^migration-0004][^migration-0005]
* control-api: the function runs as the table owner `control_api_migrator`. Two policies let only
  that role `SELECT` `runs` and `output_chunks`. The runtime role gets `EXECUTE` on the function,
  never these policies.[^migration-0004]
* credential-broker: the function runs as the table owner, so the runtime role needs no `SELECT`
  on `token_hash` or on the audit table. The broker tables have no RLS.[^migration-0005]
* This follows the pattern of `consume_run_token`.[^adr-0017][^research]
* Accepted disclosure: the counts are aggregate values on an internal endpoint. They can show,
  e.g., that some owner is above the run limit.[^spec]

### Threat model

* The main threat is a change that adds a defect. The PR and weekly checks address it.[^spec]
* The second threat is drift in platform or configuration. The runtime checks of each
  environment address it.[^spec]
* A malicious maintainer is out of scope.[^spec]
* Platform guarantees are trusted: Temporal, the database, and Kubernetes behave as their
  documentation says.[^spec]
* The credential information-flow model (User Story 4) is a later feature. Until then, the
  constitution I credential probe stays the evidence.[^spec]

### Consequences

* Good, because a failed property shows a counterexample with each step before the change
  merges.[^spec]
* Good, because the conformance checks link the proofs to the real code, so model drift
  fails.[^spec]
* Good, because each property has a seeded defect, so a vacuous property cannot pass.[^spec]
* Good, because prod gets only read-only counts; no user data leaves the service.[^spec]
* Bad, because the proofs hold only within their bounds and reductions. Protocol safety at 3 runs
  is a random simulation, not a proof.[^verify-readme]
* Bad, because `redact`, `sanitize_reason`, and `format_token` have no proof, only a bounded
  exhaustive test over a small alphabet.[^exhaustive]
* Bad, because the project adds two tool families: Quint with a JVM, and Kani with its own Rust
  nightly.[^plan][^verify-readme]
* Bad, because `quint-connect` is at 0.1.x and its API can change. Fallback: a small driver on the
  `itf` crate.[^research]
* Bad, because two services get new runtime code (probes and health endpoints), although the
  feature otherwise adds checks only.[^plan]
* Neutral, because a runtime probe can report a false positive. P-CHUNK-01 did: `ended_at` used
  the transaction start time, so a chunk that held the row lock could be later than `ended_at`.
  `set_final_state.sql` now uses `clock_timestamp()`.[^ended-at-fix]

### Confirmation

* `task verify:coverage` fails if a property has no check, no seeded defect, no level, or a level
  that the levels table does not give to its check.[^verify-readme]
* `task verify:mutants` fails if a seeded defect survives or no longer applies.[^verify-readme]
* The CI job `image` needs the job `verify`.[^ci-verify]

## Pros and Cons of the Options

### Verus for pure functions only

* Good, because its proofs are unbounded.[^adr-0016]
* Bad, because it needs a rewrite inside `verus!` and has weak `str` support; the redaction code
  is string-heavy.[^research]
* Bad, because it cannot check the protocol.[^plan]

### TLA+ with TLC only

* Bad, because it has no types, a weaker test runner, and no ready conformance link to
  Rust.[^research]

### P language

* Bad, because it gives systematic testing, not proofs, and needs a .NET toolchain.[^research]

### Stateright

* Bad, because its liveness support is weak, and the model would drift into the code
  style.[^research]

### One monolithic model at the repository root

* Bad, because a slice would depend on a root file for its conformance test.[^research]

### The same runtime checks in each environment

* Bad, because synthetic runs and history export in prod cost budget and touch user
  data.[^research]

## More Information

* Supersedes [ADR-0016](adr-0016-verus-formal-verification.md) (proposed 2026-12-09, never
  accepted). Verus stays an option for later pure numeric code.[^research]
* Records the exception to [ADR-0017](adr-0017-data-ownership-rls-cls.md) for the invariant
  probe functions.[^migration-0004]
* The constitution amendment 3.1.0 (Principle VII: a formal check for each protocol and credential
  property) depends on this ADR.[^research] The owner approved both with the merge of pull
  request #2 on 2026-12-11; constitution 3.1.0 is in force.[^owner-acceptance]
* The owner confirmed on 2026-12-11: Kani replaces Verus, the two services get invariant probes,
  and the prod gate and probe are built and tested offline only, because prod is
  undeployed.[^plan]

### State on 2026-12-11

* Built: the four Quint models and their mutants (User Story 1), the Kani proofs and Kani mutants,
  the release-clean check, and the probes and health endpoints of control-api and
  credential-broker.[^us1-commit][^us3-commit][^ended-at-fix]
* Built: the bounded exhaustive tests; the split of the CI job `verify` into parallel jobs
  to fit 10 minutes.[^exhaustive]
* Built after this ADR was written (commits f7396a4, 03e448a, 9a51ad4): the conformance drivers and the history checker (User Story 2), `verify:runtime`,
  the prod gate in `promote.sh`, and the weekly workflow.[^plan]

### P-AUDIT-03 as a runtime monitor (2026-12-12; replaced the same day)

* Replaced by the next section: the owner chose the sweeper later on 2026-12-12.[^t095-sweeper]

* Decision: P-AUDIT-03 (no audit record stays `pending` longer than the configured age) is a
  runtime monitor, not a formal check. The project owner decided it on 2026-12-12.[^plan-deviations]
* Reason: the code does not ensure the property. A record stays `pending` by design if the broker
  stops after the upstream call, and no step ends old records. A model with these failure steps
  fails the property; a model without them proves it only by assumption.[^plan-deviations][^properties-audit]
* Check: the credential-broker invariant probe counts old `pending` records in dev, test, and prod.
  Its seeded defect is an old `pending` record in the probe test. The coverage list shows the
  property as not covered.[^properties-audit]
* Consequence: a deviation from Principle VII (a formal check for each credential property),
  recorded in the Complexity Tracking of spec 002.[^plan-deviations]
* Rejected for now: a broker step that ends old `pending` records, then a model with a seeded
  defect. It is a product change outside the scope of spec 002.[^plan-deviations]
* The same day, the owner amended FR-012a: the protocol properties are proved at 1 run; at 3 and
  6 runs a random search checks them, and the run limit is proved.[^plan-deviations]

### P-AUDIT-03 closed by the audit sweeper (2026-12-12, T095)

* Decision: credential-broker gets an audit sweeper. It ends each `pending` record older than
  the sweep age with the final outcome `unknown_result`. The project owner chose it on
  2026-12-12 ("add a sweeper"). It replaces the runtime-monitor decision.[^t095-sweeper]
* Sweep age: the configured age minus the sweep interval minus the 5 s sweep deadline, at least
  310 s (the longest wait of a live request).[^t095-sweeper]
* Check: the run-token model has a clock and a sweep step. TLC proves P-AUDIT-03 under a timing
  assumption: a sweep runs at least once per interval, and each sweep succeeds. Two model mutants
  and one code defect are seeded. The conformance check drives the real sweep.[^t095-sweeper]
* Status: `conformance_checked`, as P-TOKEN-02: the rule is SQL.[^t095-sweeper]
* Consequence: the Principle VII deviation of P-AUDIT-03 is closed. A broker or database outage
  breaks the timing assumption; the invariant probe still counts old `pending` records, so it
  detects that case at runtime.[^t095-sweeper]

### When to revisit

* If `quint-connect` changes its API: move the drivers to the `itf` crate.[^research]
* If a newer Kani fits `redact`, `sanitize_reason`, or `format_token` in its budget: replace the
  bounded exhaustive test with a proof.[^us3-commit]
* If prod gets a telemetry backend: add alerting on the probe gauge.[^research]

[^spec]: spec 002: user stories 1-4, FR-001 to FR-023, SC-001 to SC-008, Assumptions incl. threat model and accepted disclosure
[^research]: spec 002 research.md R1-R10: Quint, quint-connect risk, Kani not Verus, mutants, slice models, environment levels, ADR-0021
[^plan]: spec 002 plan.md: confirmed owner decisions of 2026-12-11 (Kani replaces Verus, probes, offline prod gate), Complexity Tracking
[^verify-readme]: tools/verification README at 37a281c: TLC through Quint, reductions, random search not a proof, memory budget, blocked Kani checks, levels table
[^bounds]: bounds.yaml at 37a281c: profiles pr and full, Kani bounds lowered to 8 bytes, measured times and peak memory
[^ci-pins]: ci.yml at 37a281c: Quint 0.35.0, Apalache 0.62.4, JDK 21.0.13.1+2, Kani 0.68.0, cargo-mutants 27.1.0, quint-connect 0.1.2, itf 0.4.0
[^ci-verify]: ci.yml at 37a281c: job verify; job image needs verify
[^us1-commit]: commit 1a42783: three component models and the protocol model, TLC at pr bounds 143 s, 19 model mutants killed, memory budget per check
[^us3-commit]: commit 37a281c: Kani proves is_sensitive_field, run id, header extraction; redact, sanitize_reason, format_token blocked in 4 GiB / 5 min
[^exhaustive]: commit c81aae6: bounded exhaustive tests replace the blocked Kani checks (exhaustive.yaml, exhaustive_check.py, spec FR-007, research R4); status bounded; CI verify split into parallel jobs
[^memory-incident]: Session note 2026-12-11: local VM crash from memory exhaustion led to the memory budget per check
[^migration-0004]: control-api migration 0004 header: invariant_violations() counts only, SECURITY DEFINER, two SELECT policies for the migrator role, exception to ADR-0017
[^migration-0005]: credential-broker migration 0005 header: invariant_violations() counts only, SECURITY DEFINER as table owner, no RLS on broker tables
[^ended-at-fix]: commit 96ac798: set_final_state.sql sets ended_at = clock_timestamp(), fixing a P-CHUNK-01 probe false positive
[^adr-0016]: ADR-0016 (proposed): Verus for pure, synchronous security-boundary Rust functions
[^adr-0017]: ADR-0017 (proposed): runtime role NOBYPASSRLS, forced RLS on owner_id, SECURITY DEFINER consume_run_token
[^owner-acceptance]: Pull request #2, merged by the project owner 2026-12-11T22:12:21Z (merge commit 1679825): its body asked to approve ADR-0021 and constitution 3.1.0; the merge is that approval
[^plan-deviations]: spec 002 plan.md Complexity Tracking at ddcabcc: P-AUDIT-03 runtime monitor, not a formal check; FR-012a amended (proof at 1 run); owner decisions 2026-12-12
[^properties-audit]: properties.yaml at 2d116a2: P-AUDIT-03 not_covered, check probe-credential-broker, levels dev, test, prod; seeded defect in the probe test
[^t095-sweeper]: Working tree of 2026-12-12, not committed (spec 002 T095): audit sweeper internal/sweep.rs, migration 0006 (unknown_result), properties.yaml P-AUDIT-03 conformance_checked, model run_tokens.qnt (tick, sweep), plan.md Complexity Tracking; owner decision 2026-12-12 "add a sweeper"
[^adr-log]: Bundle log 2026-12-11: ADR-0021 added as draft (proposed), then accepted; ADR-0016 superseded
