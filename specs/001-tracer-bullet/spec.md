# Feature Specification: Tracer Bullet — End-to-End Run

**Feature Branch**: `001-tracer-bullet`

**Created**: 2026-12-08

**Status**: Draft

**Input**: User description: "tracer bullet: thinnest end-to-end path through all framework layers, with a minimal UI and CLI (start a run, stream output live, stop)"

## Purpose

This feature is the first, thinnest path through every layer of the framework.
It delivers minimal function and keeps its code as the skeleton of the product.
Later features add capabilities inside this skeleton.

A **run** is one request from a user to the model, executed by the framework.
In this feature, a run is one prompt from the user and one streamed answer from the model.
The run uses no tools, no handoff, no transfer, and no subagents.

## Clarifications

### Session 2026-12-08

- Q: How does a user open a run that was started somewhere else, e.g. a run started in the CLI and then viewed in the UI? → A: The UI and the CLI show a list of runs (newest first); the user picks one or uses its run ID.
- Q: When a user stops a run, is the output that was already produced kept and still visible? → A: Yes; partial output stays visible with the state "stopped".
- Q: How many runs may be in progress at the same time in one environment? → A: A configurable maximum; a start above it is rejected with a readable reason.

### Session 2026-12-11

- Q: How does the user move through the UI, and what does the run list show in empty, long, unknown-ID, and error cases? → A: The UI opens on the start form; each view leads to the start form and the run list; a new run opens at once; each run has its own link; the list loads in pages; empty, unknown-ID, and load-failure cases get readable messages (FR-007c).
- Q: Does the run list update run states live, or only the run view? → A: The list shows each run's state at the time it loads; the run view shows the state live.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Start a run and see the answer live in the UI (Priority: P1)

A user opens the UI, enters a prompt, and starts a run.
The answer from the model appears in the UI while the model produces it.
When the answer is complete, the UI shows the run as completed.

**Why this priority**: it proves the full path from a user to the model and back.
Without it, no other story has value.

**Independent Test**: start a run from the UI with a short prompt.
The answer appears in parts before the run completes, and the final state is "completed".

**Acceptance Scenarios**:

1. **Given** the UI is open, **When** the user enters a prompt and starts a run, **Then** the
   UI shows the run as "running" and shows the first part of the answer before the answer is
   complete.
2. **Given** a run is running, **When** the model finishes the answer, **Then** the UI shows the
   full answer and the state "completed".
3. **Given** the user enters an empty prompt, **When** the user tries to start a run, **Then** the
   run does not start and the UI tells the user that a prompt is required.

---

### User Story 2 - Stop a running run (Priority: P2)

A user stops a run while the answer is streaming.
The output stops, and the run shows the state "stopped".

**Why this priority**: real-time control is a core principle. Stop is the smallest control action.

**Independent Test**: start a run with a prompt that produces a long answer, then stop it.
No new output appears after the stop, and the final state is "stopped".

**Acceptance Scenarios**:

1. **Given** a run is streaming output, **When** the user stops it, **Then** no further output
   appears, the output produced so far stays visible, and the run shows the state "stopped".
2. **Given** a run is completed, **When** the user tries to stop it, **Then** the state stays
   "completed" and the user is told that the run already ended.

---

### User Story 3 - Same actions from the CLI (Priority: P3)

A user starts a run, follows its output live, and stops it from the CLI.
The CLI offers the same actions as the UI.
The CLI can print machine-readable output for scripts and automated tests.

**Why this priority**: it proves that the UI and the CLI are equal clients of one interface.
Automated end-to-end tests use the CLI.

**Independent Test**: run the scenarios of Stories 1 and 2 from the CLI only.

**Acceptance Scenarios**:

1. **Given** a terminal, **When** the user starts a run with a prompt, **Then** the CLI prints the
   answer in parts as it arrives and exits with success when the run completes.
2. **Given** a run started from the UI, **When** the user follows it from the CLI, **Then** the
   CLI shows the same output and state as the UI.
3. **Given** a run started from the CLI, **When** the user stops it from the UI, **Then** both the
   CLI and the UI show the state "stopped".

---

### User Story 4 - A run survives a framework failure (Priority: P4)

A framework component that executes runs fails during a run.
The run continues from where it stopped after the component recovers.

**Why this priority**: durable execution is a core principle, and the skeleton must prove it
early.

**Independent Test**: start a run, stop the component that executes runs while the run is in
progress, and restart it. The run reaches "completed" or "stopped"; it does not stay "running"
and is not lost.

**Acceptance Scenarios**:

1. **Given** a run is running, **When** the executing component restarts, **Then** the run
   reaches a final state and the user sees that state in the UI and the CLI.
2. **Given** a run is running, **When** the user's UI disconnects and reconnects, **Then** the UI
   shows the current state and the output produced so far.

---

### Edge Cases

- If the model provider is unavailable or rejects the request: the run ends with the state
  "failed" and a reason that the user can read; the reason never contains the credential.
- If the delegated credential is missing, expired, or revoked: the run does not start, or ends
  as "failed", with a reason that tells the user to renew the credential.
- If the provider rate-limits the request: the run waits and retries within its limits, then
  completes or fails with a readable reason.
- If the user starts a second run while one is running: both runs proceed independently.
- If the number of running runs equals the configured maximum: a new start is rejected with a
  readable reason; running runs are not affected.
- If the user stops a run twice: the second stop has no effect and reports the current state.
- If the sandbox for a run cannot start: the run ends as "failed" with a readable reason.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Users MUST be able to start a run with a text prompt from the UI and from the CLI.
- **FR-002**: The system MUST reject an empty prompt before a run starts.
- **FR-003**: The system MUST stream the model's answer to the user while the model produces it.
- **FR-004**: Users MUST be able to stop a running run from the UI and from the CLI.
- **FR-005**: After a stop, the system MUST NOT deliver further output for that run. The output
  produced before the stop MUST stay visible with the state "stopped".
- **FR-006**: Each run MUST have exactly one of the states: "running", "completed", "stopped",
  "failed".
- **FR-007**: Users MUST be able to see the state and the output so far of a run, from the UI and
  from the CLI, including after a reconnect.
- **FR-007a**: The UI and the CLI MUST show a list of runs, newest first, with each run's
  identifier, state, and start time. Users MUST be able to open a run from the list or by its
  identifier.
- **FR-007b**: The system MUST limit the number of running runs per environment to a
  configured maximum and MUST reject a start above it with a readable reason.
- **FR-007c**: The UI MUST open on the start form. From each view, the user MUST be able to
  reach the start form and the run list. After a start, the UI MUST show the new run. Each run
  MUST have its own link that reopens it with its current state and output. The run list MUST
  load in pages, newest first, and let the user load more runs. An empty list MUST say that no
  run exists yet. An unknown run identifier MUST give a readable "run not found" message. If the
  list cannot load, the UI MUST show a readable reason and let the user retry. The list shows
  each run's state at the time it loads; the run view shows the state live.
- **FR-008**: The UI and the CLI MUST use the same public interface. Each action available in one
  MUST be available in the other.
- **FR-009**: The CLI MUST offer machine-readable output.
- **FR-010**: A run MUST survive a restart of the component that executes it and reach a final
  state.
- **FR-011**: The work of each run MUST execute inside an isolated sandbox. The sandbox denies
  network access, privileges, and resources by default, except the path to the model provider.
- **FR-012**: The run MUST use the user's delegated credential to call the model. The sandbox, the
  run, its output, logs, traces, and stored history MUST NOT contain the credential.
- **FR-013**: An automated test MUST prove that code inside the sandbox cannot read the
  credential.
- **FR-014**: Each use of the credential MUST be recorded in an audit record with the run and the
  time, without the credential value.
- **FR-015**: The system MUST run in dev, test, and prod from one build, with differences only in
  configuration.
- **FR-016**: Each framework service and the sandbox runner MUST emit structured logs, metrics,
  and traces that correlate to the run, without secrets.
  The sandbox runner meets this through agent-runtime: agent-runtime reads the runner's JSON-line
  events and emits them as logs, metrics, and spans of the run.
  The runner exports no telemetry itself, because the sandbox denies network egress (FR-011).
  This requirement does not apply to the clients (the UI and the CLI).
- **FR-017**: The tracer bullet serves a single user without login. The UI and the interface
  MUST be reachable only from the developer machine in dev and from the internal network in test
  and prod. User sign-in comes in a later feature.

### Key Entities

- **Run**: one execution of one prompt. Attributes: identifier, prompt, state, output so far,
  start time, end time, failure reason.
- **Delegated credential**: the user's Claude credential, held by the framework. Users and
  operators reference it; runs and sandboxes never see its value.
- **Credential use record**: audit entry for one use of the credential. Attributes: run
  identifier, time, result. No credential value.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: 100% of runs started with a valid prompt reach a final state ("completed",
  "stopped", or "failed"); none stay "running".
- **SC-002**: In each run, the user sees the first part of the answer before the answer is
  complete.
- **SC-003**: After a stop, 0 further output parts appear, within the control-latency budget set
  by evals.
- **SC-004**: 100% of the scenarios of Stories 1 and 2 pass from the UI and from the CLI.
- **SC-005**: In 100% of test runs, a search of output, logs, traces, and stored history finds
  0 occurrences of the credential.
- **SC-006**: A run survives a restart of its executing component in 100% of test attempts.
- **SC-007**: The same build passes the end-to-end scenarios in dev and in test without rebuild.
- **SC-008**: An idle system (no running runs) holds no per-run compute; idle CPU and memory are
  within the budgets set by evals.

## Assumptions

- The model call uses default settings; the user enters only the prompt.
- One conversation turn per run; no follow-up prompts in this feature.
- The credential is set up by the operator through configuration for each environment: the
  developer's own subscription in dev, an API key in test and prod.
- Runs are kept for the lifetime of the environment; retention rules come in a later feature.
- Budget numbers are set by evals and a rubric, as recorded in the architecture bundle.

## Dependencies

- The architecture decisions in the OKF bundle [`knowledge/`](../../knowledge/index.md), read with the `okf-consume` skill.
- A valid Claude credential for each environment.

## Out of Scope

- Tools, handoff, transfer, and subagents.
- Pause, resume, and steer actions other than stop.
- Multiple conversation turns.
- Visual design of the UI beyond the actions in this spec.
- User accounts and sign-in.
