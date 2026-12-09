# agent-runtime internal contracts (v1)

- **Owner**: agent-runtime.
- **Callers**: control-api (starts and stops runs through Temporal); the sandbox pod (runner process).
- **Network**: internal only (Temporal and the cluster network).

Related: [ingest API](../../../control-api/api/v1/internal.md) (target of `reportState` and chunk forwarding), [broker API](../../../credential-broker/api/v1/README.md) (target of `issueRunToken` and `revokeRunToken`).

## 1. Temporal: run workflow

- **Task queue**: `<agent-runtime prefix>.runs` (prefix from configuration).
- **Workflow type**: `agent-runtime.RunWorkflow`.
- **Workflow ID**: `run-<run id>`.
- **Input**: `{ runId, ownerId, prompt }`.
- **Signal** `stop`: no payload. Cancels the sandbox activity; the final state is `stopped`. If
  the stop is set when `executeInSandbox` ends (e.g. both reach the workflow in one task), the
  final state is `stopped`, whatever the activity result.
- **Query** `state`: returns `{ state, failureReason? }`.
- **Result**: `{ state, failureReason? }`.
- **Activities** (all idempotent, keyed by `runId`; each takes one input, a bare `runId` string
  or an object):
  - `issueRunToken(runId)` → `{ secretName }` — calls the broker and writes the token into a
    per-run Kubernetes Secret; the token never enters workflow history.
  - `executeInSandbox({ runId, ownerId, prompt, secretName })` — creates the pod (name
    `run-<runId>`), follows its log stream, forwards events to control-api (with `X-Owner-Id`),
    heartbeats `lastSeq`. On retry it reattaches to the same pod. On cancel it stops
    forwarding and keeps the pod: a cancel is not always a stop (e.g. a timed-out attempt whose
    retry already follows the pod). After a stop, the workflow deletes the pod through
    `deleteSandboxPod`.
    If control-api answers `409` to chunks (the run has ended there, e.g. a stored stop), it
    stops forwarding, deletes the pod, and succeeds.
    Retry policy: at most 3 attempts; a runner `error` line is non-retryable. When attempts
    end, the run ends `failed`.
  - `deleteSandboxPod(runId)` — deletes the pod `run-<runId>`. The workflow calls it once after
    `executeInSandbox`, whatever its outcome (success, stop, failure, retries used up,
    heartbeat or start-to-close timeout), and before `revokeRunToken`. The pod is deleted when the run ends.
    A missing pod (`404`) is success. If the delete still fails after its attempts, the
    workflow ignores it; the run state does not change. Workflow patch marker:
    `delete-sandbox-pod` (histories without it replay without the call).
  - `revokeRunToken(runId)` — always runs exactly once at the end: after success, stop, or
    failure, and also when `issueRunToken` fails (a token may exist after a lost response;
    revoke is idempotent).
  - `reportState({ runId, ownerId, state, failureReason? })` → `{ state, failureReason? }` or
    `null` — calls the control-api ingest endpoint with `X-Owner-Id`. Returns the final state
    that control-api holds (its answer); `null` if the answer has none. Control-api holds the
    final state: the workflow result and the `state` query take the returned state, e.g.
    `stopped` if a stop was stored after `executeInSandbox` ended but before the report.
- **Timeouts and retries**:
  - `executeInSandbox`: start-to-close 30 min (upper bound for one run), heartbeat timeout 30 s.
  - Worker shutdown (SIGTERM): the worker stops polling and waits for running activities at most
    `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` (5 s). Then a running `executeInSandbox` stops
    forwarding, keeps the pod, and ends with a retryable failure (`WorkerShutdown`) that carries
    the last heartbeat. Another worker retries at once (no wait for the heartbeat timeout) and
    reattaches from `lastSeq`. The Deployment's `terminationGracePeriodSeconds` exceeds the grace
    period plus the telemetry flush.
  - `issueRunToken`, `deleteSandboxPod`, `revokeRunToken`: start-to-close 30 s, at most 5
    attempts.
  - `reportState`: start-to-close 30 s; retries until it succeeds (backoff from 0.5 s, at most
    60 s between attempts). Control-api holds the state users see: a dropped report leaves the
    run `running` there and holds a slot of the run limit (SC-001, FR-007b).
- **Failures**: an activity failure ends the run with result `{ state: failed, failureReason }`;
  the workflow itself does not fail. `failureReason` is readable and contains no secrets.
  If `revokeRunToken` still fails after its attempts, the workflow ignores it: the run token
  expires at the broker. If `reportState` fails with a non-retryable error, the workflow ignores
  it, and the result keeps the final state.

## 2. Sandbox runner: process contract

- **Input (environment)**: `RUN_ID`, `RUN_PROMPT` (the user's prompt text, required; set in the pod spec; length capped by the control-api max prompt length; see research R14),
  `ANTHROPIC_BASE_URL` (the broker), `ANTHROPIC_API_KEY` (the run token, not the credential),
  `RUNNER_MODEL` (model name, required), `RUNNER_BACKEND` (`messages_api` or `agent_sdk`,
  required), `RUNNER_STATE_DIR` (absolute path to a writable directory; required for
  `agent_sdk`), limits from configuration. A missing variable gives an
  `error` line that names it.
- **Retries**: on `429` or `529`, at most 5 model requests in total and at most 40 s; then
  `error`. On `401`, the `error` reason tells the user to renew the credential; `messages_api`
  does not retry, `agent_sdk` sends at most 3 requests (the Claude Code CLI retries internally).
- **Answer length**: no total limit; the 40 s limit applies only to retries, before the first
  `chunk`. The `executeInSandbox` start-to-close timeout is the outer limit.
- **Stalled stream**: if no stream data arrives for 60 s, the runner stops the request.
  It then writes an `error` line, e.g. "model stream stalled: no data from the model for 60 s".
  The 60 s limit is longer than the 40 s retry limit, so a wait between retries never trips it.
- **Output (stdout, JSON lines)**:
  - `{"type":"chunk","seq":N,"text":"..."}`
  - `{"type":"done"}`
  - `{"type":"error","reason":"..."}` — readable, no secrets.
- **Exit code**: `0` after `done`; non-zero after `error`.
- **Tools**: none in this feature.

The runner sends the run token to the broker as `x-api-key`. See the [broker model proxy](../../../credential-broker/api/v1/README.md#model-proxy).

## Source and change rule

- **Source**: `specs/001-tracer-bullet/contracts/internal-contracts.md` §1 and §4.
- **Change rule**: Changes to v1 MUST stay backward compatible. Breaking changes go to v2. Update the spec copy and this file in the same commit.
- **Check**: `tools/check-contracts.sh`.
