---
type: Architecture Section
title: "6. Runtime View"
description: "arc42 section 6: concrete behavior and interactions of the building blocks, described as scenarios."
tags: [arc42, architecture, arc42-section-06]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T17:34:32Z" }
sources:
  - id: internal-contracts
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/270c20756994e59cf72f002053876ac314e634d7/specs/001-tracer-bullet/contracts/internal-contracts.md
    title: "internal-contracts.md: RunWorkflow input, token Secret, timeouts, worker loss, CLI exit codes"
    last_modified: "2026-12-10T03:00:23+02:00"
  - id: workflow-code
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/270c20756994e59cf72f002053876ac314e634d7/services/agent-runtime/internal/workflows/run.rs
    title: "run.rs RunWorkflow: cleanup order, 3 sandbox errors, redacted reason of 500 chars"
    last_modified: "2026-12-10T03:00:23+02:00"
  - id: sandbox-code
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/270c20756994e59cf72f002053876ac314e634d7/services/agent-runtime/internal/activities/sandbox.rs#L1-L53"
    title: "sandbox.rs header: prompt env var, chunk batches, heartbeat lastSeq, reattach, no pod delete"
    last_modified: "2026-12-10T02:11:02+02:00"
  - id: control-api-code
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/9c592dd522aae9a2a2736c008a22fb1fe42eb608/services/control-api/internal
    title: "control-api internal/ (T203): run limit 429, start errors, reconciler, NOTIFY, SSE resume, stop, 409"
    last_modified: "2026-12-10T19:34:32+02:00"
  - id: dev-record
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/270c20756994e59cf72f002053876ac314e634d7/deploy/environments/dev/README.md?plain=1#L149-L172"
    title: "dev README US4 record: kill, delete, rollout end on attempt 2, one pod, one request"
    last_modified: "2026-12-10T03:13:05+02:00"
---

This section shows how the building blocks cooperate at run time, in five scenarios.
The scenarios cover the main use case (start and stream), the control action (stop), and two
error cases (worker restart, provider failure). The blocks are those of the
[Building Block View](05-building-block-view.md).

## Scenario 1: Start a run

```mermaid
sequenceDiagram
  actor U as User (UI or CLI)
  participant C as control-api
  participant T as Temporal
  participant A as agent-runtime
  participant B as credential-broker
  participant K as Kubernetes API
  participant R as sandbox runner
  U->>C: POST /v1/runs
  C->>C: store run (running)
  C->>T: start RunWorkflow run-#lt;runId#gt;
  T->>A: issueRunToken
  A->>B: POST /internal/v1/run-tokens
  B-->>A: run token
  A->>K: create Secret and Kata pod run-#lt;runId#gt;
  K-->>R: start runner (RUN_PROMPT)
  R->>B: model request (x-api-key: run token)
  B->>B: swap token for the credential
```

1. The UI or the CLI sends `POST /v1/runs` with the prompt.
2. control-api validates the prompt and stores the run in state `running`. The store enforces the configured maximum of running runs. Above it: `429`.[^control-api-code]
3. control-api starts `agent-runtime.RunWorkflow` with the workflow ID `run-<runId>` and the input `{ runId, ownerId, prompt }`.[^internal-contracts]
4. If Temporal rejects the start: the run ends `failed` with a readable reason. If the start outcome is unknown (e.g. a timeout): the run stays `running`, and the reconciler starts the workflow or reads its state (task T203).[^control-api-code]
5. The workflow runs `issueRunToken`. The broker issues a run token. agent-runtime writes it into a per-run Kubernetes Secret. The token never enters workflow history.[^internal-contracts]
6. The workflow runs `executeInSandbox`. It creates the Kata pod `run-<runId>`. The prompt is the env var `RUN_PROMPT`.[^sandbox-code]
7. The runner calls the model through the broker with the run token. The broker replaces the token with the real credential.[^internal-contracts]

If control-api stops between steps 2 and 3, the reconciler starts the workflow later. A run that already has a workflow is left alone.[^control-api-code]

**Notable:** the run token never enters workflow history. The prompt enters the sandbox only as an environment variable ([ADR-0014](decisions/adr-0014-prompt-delivery-as-env-var.md)).[^internal-contracts]

## Scenario 2: Stream the answer

1. The runner writes JSON lines on stdout: `chunk` (with `seq`), then `done` or `error`.[^internal-contracts]
2. `executeInSandbox` follows the pod log. It forwards chunks in batches to `POST /internal/v1/runs/{id}/chunks`.[^sandbox-code]
3. It heartbeats `{ lastSeq, sandboxErrors }` after each batch and at a fixed interval.[^sandbox-code]
4. control-api stores the chunks. Duplicate `seq` values are ignored. It notifies listeners with PostgreSQL `NOTIFY`.[^control-api-code]
5. Clients read `GET /v1/runs/{id}/events` (SSE). Each `chunk` event has `id: <seq>`. One `state` event ends the stream.[^control-api-code]
6. After a lost connection, the client sends `Last-Event-ID`. The stream continues with the next `seq`: no gap, no duplicate.[^control-api-code]
7. After `done`, the workflow runs `deleteSandboxPod`, then `revokeRunToken`, then `reportState(completed)`.[^workflow-code]

**Notable:** output does not pass through Temporal. Workflow history stays small, and a client can reconnect at any `seq` ([Solution Strategy](04-solution-strategy.md)).

## Scenario 3: Stop a run

1. The UI or the CLI sends `POST /v1/runs/{id}/stop`.
2. If the run is final: `200` with the current run. Nothing changes.[^control-api-code]
3. Else control-api sends the `stop` signal to `run-<runId>`, then stores `stopped`. From then on, the ingest API answers `409` to chunks.[^control-api-code]
4. The workflow cancels `executeInSandbox`. The activity stops forwarding and keeps the pod.[^workflow-code]
5. The workflow deletes the pod through `deleteSandboxPod`, revokes the token, and reports `stopped`.[^workflow-code]
6. The text so far stays. The CLI exits `2`.[^internal-contracts]

## Scenario 4: Worker restart during a run

The run survives the loss of the agent-runtime worker. The sandbox pod keeps running.[^internal-contracts]

- **Crash** (the worker pod is killed): Temporal detects the loss after the heartbeat timeout (30 s). The retry starts on another worker.[^internal-contracts]
- **SIGTERM** (delete or rollout): the worker waits at most `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` (5 s). Then `executeInSandbox` ends with the retryable failure `WorkerShutdown`. The retry starts at once.[^internal-contracts]
- The retry reads `lastSeq` from the last heartbeat. It reattaches to the same pod and forwards only chunks after `lastSeq`.[^sandbox-code]
- Worker losses do not use the sandbox error budget (3 attempts). A safety cap allows 20 worker losses.[^internal-contracts]
- The schedule-to-close timeout (60 min) bounds `executeInSandbox` over all attempts. Then the run ends `failed`.[^internal-contracts]
- Two attempts can be live at once. So no attempt deletes the pod. Only the workflow deletes it.[^sandbox-code]

Dev result: in each of the modes `kill`, `delete`, and `rollout`, the run ended on attempt 2 with one sandbox pod and one model request.[^dev-record]

## Scenario 5: Model provider or sandbox fails

1. Any activity failure ends the run `failed`. This is a workflow result, not a workflow failure ([Crosscutting Concepts](08-crosscutting-concepts.md)).
2. A sandbox error is retried. The attempt with the third sandbox error ends the run.[^workflow-code]
3. The workflow builds a readable reason, e.g. "The run failed in its sandbox: …". Each word that holds `rtk_` or `sk-ant-` becomes `[redacted]`. The reason has at most 500 characters.[^workflow-code]
4. The workflow still deletes the pod, revokes the token, and reports `failed` with the reason.[^workflow-code]
5. Clients show the state `failed` and the reason. The CLI exits `3`.[^internal-contracts]

[^internal-contracts]: internal-contracts.md: RunWorkflow input, token Secret, timeouts, worker loss, CLI exit codes
[^workflow-code]: run.rs RunWorkflow: cleanup order, 3 sandbox errors, redacted reason of 500 chars
[^sandbox-code]: sandbox.rs header: prompt env var, chunk batches, heartbeat lastSeq, reattach, no pod delete
[^control-api-code]: control-api internal/ (T203): run limit 429, start errors, reconciler, NOTIFY, SSE resume, stop, 409
[^dev-record]: dev README US4 record: kill, delete, rollout end on attempt 2, one pod, one request
