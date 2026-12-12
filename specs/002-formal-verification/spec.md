# Feature Specification: Formal Verification of Framework Correctness

**Feature Branch**: `002-formal-verification`

**Created**: 2026-12-11

**Status**: Draft

**Input**: User description: "Add formal methods to the project to verify that the code is correct."

## Purpose

Tests prove that the framework works for the cases that a person wrote.
Formal verification proves that a property holds for **all** cases inside a stated bound.

This feature adds formal verification to the framework.
It covers the properties whose failure is most expensive:

- the credential never reaches an agent (constitution I; a later feature, see User Story 4);
- a run survives failures and always cleans up (constitution II);
- the run lifecycle, the run limit, the run token, and the credential audit keep their rules.

A **property** is one rule that the system must keep, e.g. "a final run state never changes".
A **model** is a precise, executable description of one part of the system.
A **check** is one automatic run that proves a property, or shows a counterexample.
A **counterexample** is a step-by-step sequence of events that breaks a property.

## Clarifications

### Session 2026-12-11

- Q: Which user stories must the first release deliver before this feature counts as done? → A: User Story 1, User Story 2, and User Story 3. User Story 4 moves to a later feature.
- Q: Should formal verification become a rule in the project constitution, or stay a rule of this feature only? → A: Amend the constitution (MINOR): Principle VII requires formal checks for protocol and credential properties.
- Q: How large must the proof bounds be on each pull request for the lifecycle protocol model? → A: 3 runs, a run limit of 2, 2 worker restarts, and 2 retries per step. The weekly run doubles each bound.
- Q: If no planted defect can make a property fail, should CI block the merge, or only report a warning? → A: Block the merge. Each property needs at least one seeded defect that makes its check fail.
- Q (plan input): Do all environments run the same verification? → A: No. Proofs run on the commit (pull request and weekly CI), not in an environment. Each environment gets runtime checks of the same properties, scaled to its role: dev and test run the heavy checks; prod runs only light, read-only invariant health checks.
- Q (checklist review): Which light checks run in prod? → A: Invariant probes plus a new read-only health check of each service's dependencies (database, Temporal). Readiness stays on the TCP probe.
- Q (checklist review): Do exported workflow histories leave their environment? → A: No. Histories stay on the runner of their environment; only check results (property, pass or fail, step number) become CI artifacts.
- Q (checklist review): What happens on an invariant violation in prod? → A: The probe command after each promotion is the trigger: exit 1 → the operator opens an issue and decides about a rollback. Alerting waits for a telemetry backend (ADR-0013).
- Q (checklist review): Can a prod promotion bypass a weekly run that failed because of a tool problem? → A: No. The operator starts the weekly run again on demand.

### Session 2026-12-12

- Q (convergence): How does P-AUDIT-03 (no record stays `pending` too long) get a formal check? → A: Add a credential-broker sweeper that ends `pending` records older than a configured age; model it and check it by conformance. This is the one runtime change of this feature.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Prove the run lifecycle and run token protocol (Priority: P1)

A maintainer changes how runs start, stop, end, or recover.
One command checks the run lifecycle protocol against its properties.
The protocol includes control-api, the run workflow, the reconciler, the credential broker, and a worker restart.
If a property breaks: the maintainer sees a counterexample before the change merges.

Properties in scope (each one is from `specs/001-tracer-bullet/data-model.md` or the runtime view):

- A final state (`completed`, `stopped`, `failed`) never changes.
- `ended_at` is set once, on the first transition to a final state.
- A stop on a final run changes nothing.
- The number of `running` runs never exceeds the configured maximum.
- No output chunk is stored after its run is final; chunk sequence numbers strictly increase per run.
- A replayed chunk or a replayed workflow step changes nothing (idempotency).
- One run has at most one active run token.
- A run token never allows more requests than its limit; a revoked or expired token allows none.
- Each run that ends (any final state, any failure path, after any worker restart) eventually has its sandbox deleted and its token revoked.
- Each run that control-api stores eventually gets a workflow or a final state (reconciler), with no duplicate workflow.
- Each forwarded model request has an audit record that was written before the forward; a final audit outcome never changes.
- No audit record stays `pending` longer than a configured age. The credential-broker audit sweeper ends older `pending` records (outcome `unknown_result`); a model check and conformance check cover it, and the invariant probe checks it at runtime (amended 2026-12-12).
- No output chunk reaches control-api after the workflow reported the final state of its run.

The run limit is per owner. Until sign-in exists, one fixed owner holds all runs, so the limit per owner equals the limit per environment (spec 001, FR-007b).

**Why this priority**: these rules protect durable execution and the credential.
Concurrency and restarts break them in ways that tests rarely reach.

**Independent Test**: run the lifecycle check on `main`.
All properties pass.
Then add a known defect to a copy of the model (e.g. allow a stop to change a `completed` run).
The check fails and prints a counterexample that leads to the defect.

**Acceptance Scenarios**:

1. **Given** the protocol model and its properties, **When** a maintainer runs the check, **Then** the check reports each property as proved, within the stated bounds, or prints a counterexample.
2. **Given** a model with a seeded defect, **When** the check runs, **Then** the check fails and the counterexample shows each step, from the start state to the state that breaks the property.
3. **Given** a pull request that changes the model or the code that the model describes, **When** CI runs, **Then** CI runs the lifecycle check and a failed property blocks the merge.

---

### User Story 2 - Keep the model and the code in agreement (Priority: P1)

A model that does not match the code proves nothing about the code.
The maintainer needs evidence that the implementation behaves as its model says.

The implementation of each modelled part is checked against the model:
sequences of events that the model generates are applied to the real component.
The observed states must be states that the model allows.

**Why this priority**: without this link, the proofs of Story 1 do not validate the code.
This is the core of the user request.

**Independent Test**: run the conformance check for the run store state rules.
It passes on `main`.
Change one transition rule in the code (e.g. let a stop overwrite `failed`).
The conformance check fails and names the event sequence and the state that the model forbids.

**Acceptance Scenarios**:

1. **Given** a modelled component, **When** the conformance check runs, **Then** it applies event sequences from the model to the real component and compares each observed state with the model.
2. **Given** a code change that breaks a modelled rule, **When** the conformance check runs, **Then** the check fails and shows the failing event sequence, its length, and the seed that reproduces it.
3. **Given** a code change that adds a new state or event to a modelled component, **When** the model does not have it, **Then** the conformance check fails and names the unknown state or event.

---

### User Story 3 - Prove critical functions for all inputs (Priority: P2)

Some functions handle input that an attacker or a model controls.
Examples: telemetry redaction, failure-reason sanitizing, token format and `runId` validation, and request header parsing in the broker.
For these functions, the maintainer gets a proof for all inputs up to a stated size, not samples.

Properties in scope:

- Redaction: no output of the redaction function contains a value that it must remove, for any input up to the bound.
- Token input handling: token format, `runId`, and header validation accept only well-formed values.
- The token check rule itself (`ok` only for a known, active, non-expired token under its limit) is a database rule. User Story 1 proves it in the model, and User Story 2 links it to the code.
- The checked functions never crash, overflow, or read out of bounds for any input up to the bound.

**Why this priority**: these functions are small and high-risk.
A proof covers the edge cases that fuzzing may miss.
It depends less on Story 1 and Story 2, so it can ship on its own.

**Independent Test**: run the function-level check on the redaction function.
It proves the properties.
Remove one redaction rule.
The check fails and gives the input that leaks the value.

**Acceptance Scenarios**:

1. **Given** a function with stated properties, **When** the function-level check runs, **Then** each property is proved for all inputs up to its bound, or the check gives a failing input.
2. **Given** a function that can crash on one input, **When** the check runs, **Then** the check gives that input.

---

### User Story 4 - Prove the credential cannot reach the sandbox (Priority: P3, deferred)

**Deferred**: this story is not in the first release. A later feature delivers it.

A security reviewer needs evidence for constitution I that does not depend on test cases.
A model of the deployed system shows each place that holds the credential and each flow between components.
The check proves that no sequence of allowed flows moves the credential, or a value derived from it, into a sandbox, a prompt, a tool result, a log, a trace, or the workflow history.

**Why this priority**: constitution I already requires a test.
This story makes the argument complete, but Story 1 to Story 3 give more value per effort.

**Independent Test**: add a flow to the model that copies the credential into a log.
The check fails and shows the path from the credential to the log.

**Acceptance Scenarios**:

1. **Given** the information-flow model, **When** the check runs, **Then** it proves that the credential reaches only the credential broker and the model provider.
2. **Given** a new flow that reaches a forbidden place, **When** the check runs, **Then** it fails and prints the path.
3. **Given** a change to the network policies or service configuration, **When** the change adds a flow that the model does not have, **Then** a check fails and names the flow.

---

### Edge Cases

- **Bound too small**: a property passes only because the bound hides the defect.
  Each check states its bounds in its result. Each bound has a documented reason.
- **Check too slow**: a check that exceeds its time budget fails. It does not pass silently.
- **State explosion**: a model grows past its budget. The maintainer splits the model or reduces its bounds, and records the decision.
- **Model drift**: the code changes and the model does not. The conformance check (Story 2) fails.
- **Properties that are not in a model**: the coverage list (FR-010) shows each listed property without a check as "not covered".
- **Non-deterministic infrastructure**: Temporal, the database, and Kubernetes are modelled by their documented guarantees, e.g. at-least-once activity execution. The assumptions are listed next to the model.
- **Liveness under failure**: "eventually cleans up" assumes that a worker eventually runs again. The fairness assumptions are stated for each liveness property.
- **Histories recorded before a versioning patch**: an old history follows the old workflow, e.g. without the pod delete. It is checked against the matching legacy variant of the model, not against the current one.
- **Obsolete seeded defect**: a model change makes a seeded defect no longer apply. The mutation check fails until the defect is updated.
- **Flaky conformance step**: a difference is confirmed with the same seed before it is reported. Conformance tests use controlled time and serial database access; they do not retry.
- **Environment not available**: a level whose environment is undeployed, or whose runner is offline, is recorded as "not run" with the reason. The prod gate still applies.
- **Counterexample in a dependency**: a counterexample shows a defect outside the project, e.g. in a library. The maintainer records it as a risk.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The project MUST have a formal model of the run lifecycle protocol across control-api, the run workflow, the reconciler, the credential broker, and the sandbox. The model MUST include worker restarts, retried steps, stop requests at any point, and an unknown start outcome.
- **FR-002**: Each property listed in User Story 1 MUST be stated in the model as a safety property or a liveness property, with a link to its source requirement.
- **FR-003**: One command MUST run all model checks. It MUST report each property as proved (with its bounds) or failed (with a counterexample).
- **FR-004**: A counterexample MUST list each step, with the event and the resulting state of each modelled component.
- **FR-005**: Each modelled component MUST have a conformance check. The check MUST drive the real component with event sequences from the model and compare each observed state with the model.
- **FR-006**: The run store state rules and the run token rules MUST have a conformance check in the first release. The run workflow MUST have a conformance check that includes a worker restart.
- **FR-007**: The project MUST have function-level proofs for the functions in User Story 3: telemetry redaction, failure-reason sanitizing, token format and `runId` validation, and broker request header parsing. Each proof MUST state its input bound. The run token check rule MUST be proved by the run token model (User Story 1) and its conformance check (User Story 2).
  If the proof tool cannot check a function within its time and memory budget (FR-013) even at the smallest bound: a bounded exhaustive test MAY replace the proof of that function. The test MUST check the same property for every input up to a stated length over a stated alphabet of the relevant characters. The coverage list MUST record the alphabet, the bound, and the reason. The property status MUST then be `bounded`, not `proved`. Its seeded defects (FR-015) MUST make the test fail.
- **FR-008**: Deferred with User Story 4. A later feature MUST add an information-flow model of the credential. It MUST cover each component, data store, log, trace, and network path in the dev environment configuration.
- **FR-009**: Each model MUST list its assumptions about the platform (Temporal, the database, Kubernetes) and its fairness assumptions, each with a link to the documented guarantee. Each model MUST also list each constant that it scales down from the code (e.g. retry limits), with the reason that the scaled model still covers the same defect classes.
- **FR-010**: The project MUST keep a coverage list of properties. For each property, it MUST give its source, its check, its bounds with their reason, the code files that it describes, its verification levels, and its status: proved, bounded (a bounded exhaustive test, FR-007), conformance-checked, or not covered.
- **FR-011**: CI MUST run the model checks, the conformance checks, and the function-level proofs on each pull request that changes a model, a seeded defect, or a code file that the coverage list names. A failed check MUST block the merge.
- **FR-012**: CI MUST run each check with its full bounds at least once a week, and on demand.
- **FR-012a**: The pull request bounds of the lifecycle protocol model MUST be at least 3 runs, a run limit of 2, 2 worker restarts, and 2 retries per step. The weekly full bounds MUST be at least double each pull request bound: 6 runs, a run limit of 4, 4 worker restarts, and 4 retries per step. At these bounds the protocol model MUST be checked by a random search, and the run limit (P-LIMIT-01) MUST be proved. The other protocol properties MUST be proved exhaustively for 1 run with the same restart and retry bounds, because a proof at 2 or more runs does not finish within any budget (2026-12-12: 2 runs, more than 6.8 million states after 240 s). Each result MUST record the bounds that each part actually applied.
- **FR-013**: Each check MUST have a time budget. A check that exceeds its budget MUST fail.
- **FR-014**: Each property result MUST be reproducible: the same inputs, seed, and versions MUST give the same pass or fail. A timeout is an environment result: it MUST be reported apart from property results.
- **FR-015**: Each property MUST have at least one seeded-defect test that makes its check fail (mutation check). If a property has no seeded defect, or no seeded defect makes its check fail: CI MUST block the merge. A seeded defect MUST be added together with its property. For a runtime-only property, the seeded defect is a bad record in the probe test that gives a count of 1. A seeded defect that no longer applies MUST fail the mutation check.
- **FR-015a**: Seeded defects MUST compile and load only in verification and test builds. A check MUST show that no release build or image contains them.
- **FR-016**: The models and checks MUST NOT need a live model call, a cluster, a credential, or network access while they run (constitution VII). Tools are fetched during setup. Test data MUST use canary values only, never a real credential.
- **FR-016a**: A check output MUST NOT contain a credential or a token: console output, result files, traces, failing inputs, and CI artifacts. Failing byte inputs MUST be printed in an escaped form. Counterexamples MUST NOT be committed.
- **FR-017**: Each component MUST stay buildable, testable, and deployable on its own (constitution IX). A slice MUST NOT depend on a file outside the slice. A model of a cross-slice protocol MAY import the component models of the slices read-only, and MUST connect them only through actions of their published contracts.
- **FR-018**: The architecture documentation MUST record the decision to add formal verification, the chosen methods, and the place of the models, as an architecture decision. `AGENTS.md` MUST list the new commands and tools.
- **FR-019**: Once the constitution amendment (FR-020) is approved, each spec MUST say which of its properties need a formal check. A plan that changes a modelled protocol MUST update the model first (test-first, constitution VII).
- **FR-020**: This feature MUST amend the constitution (MINOR version). Principle VII MUST require a formal check for each protocol property and each credential property that a spec lists. The amendment MUST follow the constitution's amendment rules: a Sync Impact Report, a migration plan, maintainer approval, and an architecture decision.
- **FR-021**: Each check MUST have an assigned verification level: local, pull request, weekly, dev, test, or prod. The mapping MUST be one table in the documentation. The coverage check MUST fail if a property names a level that the table does not give to its check.
- **FR-022**: prod MUST run only light checks: the invariant probes and the dependency health checks. No synthetic runs, no history export, and no model checks run in prod.
  - A light check MUST be read-only, MUST end within 1 second, and MUST run at most once per 60 seconds (default: once per 300 seconds).
  - An invariant probe MUST return only a property id and a count per property. It MUST NOT return any value of a single record.
  - A dependency health check MUST report only the dependency name and its status (reachable or not).
  - A failed check MUST report the property or the dependency, with a fixed reason code. It MUST NOT make a service unready.
  - The probe endpoints MUST be reachable only from the service namespace and by an operator; never from a sandbox.
  - The same defaults MUST apply in each environment. An environment MAY change them through configuration.
- **FR-022a**: dev and test MAY run heavy runtime checks: synthetic runs, history export, and history validation. They MUST finish within 15 minutes in dev and within the existing gate time in test. Exported histories MUST stay on the runner of their environment; only check results MAY leave it. In test, only the runs that the current gate started are checked.
- **FR-022b**: If a post-promotion probe reports a violation: the operator MUST open an issue and decide about a rollback to the previous digests. No automatic rollback happens.
- **FR-023**: Promotion MUST carry the proofs to each environment: an image digest MUST come from a CI run with passed pull request checks. A prod promotion MUST also need, after the existing test gate, a passed weekly full-bound run on `main`:
  - its commit is the commit of the test digests or an ancestor of it;
  - it ended at most 7 days (UTC) before the promotion command runs.
  A failed weekly run blocks only prod. There is no bypass: the operator starts the weekly run again.

### Key Entities

- **Property**: one rule the system must keep. Attributes: ID, statement, kind (safety, liveness, or function), source requirement, status.
- **Model**: a precise description of one part of the system. Attributes: scope, components, events, assumptions, bounds, owner.
- **Check**: one automatic proof run. Attributes: kind (model check, mutation check, conformance check, function-level proof, history validation, invariant probe, dependency health check), properties, bounds, time budget, level, result.
- **Counterexample**: the sequence of events and states that breaks a property. Attached to a failed check.
- **Coverage list**: one entry per property, with its check and status.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: 100% of the properties listed in User Story 1 have a check with status "proved" or "conformance-checked" on `main`.
- **SC-002**: 100% of the seeded defects (at least one per property) make their check fail.
- **SC-003**: Each conformance check runs at least 1,000 event sequences per pull request run. On each pull request, each conformance check finds each of its listed seeded code defects. Each week, code mutation of the files in the coverage list leaves no surviving defect in a line that a property covers.
- **SC-004**: The pull request checks finish in under 10 minutes. Each weekly job of the full checks finishes in under 2 hours.
- **SC-005**: A maintainer who did not write a model can read a counterexample and find the defect in under 15 minutes. Measured once at acceptance, with one counterexample per model.
- **SC-006**: A maintainer can run all checks on a developer machine with one command, without a cluster or a credential.
- **SC-007**: Each defect in the run lifecycle, the token rules, or the credential flow that reaches `main` after this feature gets a new property or a new seeded defect within one release. Such defects are tracked as issues with one label, and each issue links its property or seeded defect.
- **SC-008**: The prod light checks after a promotion finish in under 1 minute. The dev runtime checks finish in under 15 minutes.

## Assumptions

- **Scope**: the first release delivers User Story 1, User Story 2, and User Story 3 for the existing tracer-bullet behaviour (`specs/001-tracer-bullet`). User Story 4 (credential information flow) is a later feature; until then, the constitution I test is the evidence. Multi-agent primitives (handoff, transfer, subagent) get models when their features exist.
- **Bounded proofs are acceptable**: properties are proved for a stated number of runs, events, and restarts (FR-012a). Unbounded proofs are not required.
- **Platform guarantees are trusted**: Temporal, the database, and Kubernetes behave as their documentation says. The project does not verify them.
- **The UI is out of scope** for proofs. Its behaviour is covered by its existing browser tests.
- **Methods are chosen in the plan**: this spec does not select a language or a tool. The plan selects the methods per story and records them as an architecture decision (FR-018).
- **Users of this feature** are the maintainers and security reviewers of the framework.
- **No change to runtime behaviour**: this feature adds checks only, with one exception: the credential-broker audit sweeper, which ends `pending` audit records older than a configured age (decision of 2026-12-12, so that P-AUDIT-03 has a formal check). The invariant probes and the dependency health checks (FR-022) add read-only queries, an internal endpoint, and metrics; they do not change a run. If a check finds a defect: the fix is a separate change with its own test.
- **Same artifact everywhere**: each environment runs the image digest that CI verified. Environments differ only by configuration.
- **Threat model**: the main threat is a change that adds a defect. The second is drift in platform or configuration, seen by the runtime checks. A malicious maintainer is out of scope.
- **Accepted disclosure**: the probe counts are aggregate values on an internal endpoint. They can show, e.g., that some owner is above the run limit. This is accepted.
- **Prod alerting**: prod has no telemetry backend yet (ADR-0013). Until it has one, the post-promotion probe command is the only active signal.
- **Existing checks stay**: unit tests, fuzzing, and coverage stay. Formal checks add to them; they do not replace them.
