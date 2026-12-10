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
    heartbeats `{ lastSeq, sandboxErrors }` (before T158: a bare `lastSeq`; both are read). On
    retry it reattaches to the same pod and continues after `lastSeq`. It never deletes the pod:
    two attempts can be live at once (e.g. a timed-out attempt on a worker that lost the server,
    and its retry), and the attempt that ends first must not delete the pod that the other
    follows. On cancel it stops forwarding; a cancel is not always a stop.
    If control-api answers `409` to chunks (the run has ended there, e.g. a stored stop), it
    stops forwarding and succeeds.
    Retries (T158): sandbox errors and worker loss have separate budgets.
    - Sandbox errors: at most 3 attempts end with a retryable sandbox error (e.g. control-api or
      the pod API unavailable). The activity counts them in `sandboxErrors`; the third is
      non-retryable. A runner `error` line is non-retryable at once.
    - Worker loss: every other end of an attempt (a `WorkerShutdown` failure, a heartbeat
      timeout, a start-to-close timeout) leaves `sandboxErrors` unchanged. The server keeps the
      heartbeat details across all of them. Safety cap: the retry policy allows
      3 + `MAX_WORKER_LOSSES` (20) attempts in all, so the retries always end.
    - When the retries end, the run ends `failed`. Workflow patch marker: `worker-loss-budget`
      (histories without it replay with the old policy: at most 3 attempts in all).
  - `deleteSandboxPod(runId)` — deletes the pod `run-<runId>`. The workflow calls it once after
    `executeInSandbox`, whatever its outcome (success, stop, failure, retries used up,
    heartbeat, start-to-close or schedule-to-close timeout), and before `revokeRunToken`. It is the only delete of
    the pod: the pod lives until the run ends (SC-008: no per-run compute after that).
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
  - `executeInSandbox`: start-to-close 30 min per attempt, heartbeat timeout 30 s.
  - `executeInSandbox` total time (T167): schedule-to-close 60 min. It counts all attempts and
    retry waits from the first schedule. This is the upper bound for one run. If it is reached,
    the run ends `failed` with the reason "The run failed in its sandbox: the run reached its
    time limit of 60 min". The workflow then deletes the pod, revokes the token and reports
    `failed`, as on every other path. Value: one run of 30 min, plus 20 worker losses of at most
    50 s each (30 s heartbeat timeout, at most 20 s retry wait), rounded up. So worker losses do
    not cut a healthy run. Retry waits: from 0.2 s, factor 2, at most 20 s. Workflow patch marker:
    `execute-time-bound` (histories without it replay with no schedule-to-close timeout).
  - Worker shutdown (SIGTERM): the worker stops polling and waits for running activities at most
    `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` (5 s; at most 10 s). Then a running
    `executeInSandbox` stops forwarding, keeps the pod, and ends with a retryable failure
    (`WorkerShutdown`) that carries the last heartbeat. Another worker retries at once (no wait
    for the heartbeat timeout) and reattaches from `lastSeq`. This is a worker loss: it does not
    use the sandbox error budget. The Deployment's `terminationGracePeriodSeconds` (30 s) exceeds
    the largest grace period plus the telemetry flush (15 s).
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
  `agent_sdk`). A missing variable gives an `error` line that names it.
- **Limits (environment)**: tuning values. If unset or empty: the default applies. Each is a
  whole number greater than 0. An invalid value gives an `error` line that names the variable.
  - `RUNNER_MAX_REQUESTS`: model requests in total, retries included. Default 5.
  - `RUNNER_RETRY_WINDOW_SECONDS`: time limit for retries. Default 40.
  - `RUNNER_REQUEST_TIMEOUT_SECONDS`: time limit for the response headers of one request.
    Default 30.
  - `RUNNER_IDLE_TIMEOUT_SECONDS`: time limit with no stream data. Default 60. It must be
    greater than `RUNNER_RETRY_WINDOW_SECONDS`.
  - `RUNNER_MAX_ANSWER_TOKENS`: answer-token cap of both backends. Default 8192.
    `messages_api` sends it as `max_tokens`. `agent_sdk` sets `CLAUDE_CODE_MAX_OUTPUT_TOKENS`.
  - agent-runtime sets each variable from `AGENT_RUNTIME_RUNNER_<same suffix>`, e.g.
    `AGENT_RUNTIME_RUNNER_MAX_ANSWER_TOKENS` → `RUNNER_MAX_ANSWER_TOKENS`. If that is unset:
    the pod gets no variable.
- **Retries**: on `429` or `529`, at most 5 model requests in total and at most 40 s (defaults); then
  `error`. On `401`, the `error` reason tells the user to renew the credential; `messages_api`
  does not retry, `agent_sdk` sends at most 3 requests (the Claude Code CLI retries internally).
  An upstream `403` gets the same reason.
- **Run-token rejection**: on the broker's `403` with the fixed run-token message
  ([broker API](../../../credential-broker/api/v1/README.md)), both backends write the reason
  "The run reached its model request limit or its access expired. Start a new run." They do
  not retry. The credential is fine: no "renew" reason.
- **Answer length**: no time limit; the 40 s limit applies only to retries, before the first
  `chunk`. The `executeInSandbox` schedule-to-close timeout (60 min,
  section 1) is the outer limit.
- **Answer-token cap**: if the model stops at the cap (`stop_reason` `max_tokens`), the runner
  keeps the `chunk` lines it wrote. It then writes an `error` line, e.g.
  "The answer reached the maximum length of 8192 tokens.", and the run ends `failed`.
  `agent_sdk`: Claude Code can start up to 3 requests to continue the answer before the runner
  stops it. The runner writes no text from them.
- **Stalled stream**: if no stream data arrives for 60 s, the runner stops the request.
  It then writes an `error` line, e.g. "model stream stalled: no data from the model for 60 s".
  The 60 s limit is longer than the 40 s retry limit, so a wait between retries never trips it.
- **Output (stdout, JSON lines)**:
  - `{"type":"chunk","seq":N,"text":"..."}`
  - `{"type":"done"}`
  - `{"type":"error","reason":"..."}` — readable, no secrets.
- **Exit code**: `0` after `done`; non-zero after `error`.
- **SIGTERM** (pod deletion): the runner aborts the model request, prints `{"type":"error","reason":"runner stopped: the sandbox received SIGTERM"}`, and exits `143` at once.
- **Sandbox bounds (pod)**: set by agent-runtime from configuration in each overlay; the runner
  does not read them.
  - `activeDeadlineSeconds` from `AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS` (T181). At least
    the `executeInSandbox` schedule-to-close bound (3600 s); the worker refuses to start below
    it. If `deleteSandboxPod` fails after its attempts, the kubelet still ends the pod (and its
    microVM) at this deadline (SC-008).
  - `ephemeral-storage` limit of the container from `AGENT_RUNTIME_SANDBOX_EPHEMERAL_STORAGE_LIMIT`,
    and `sizeLimit` of the `RUNNER_STATE_DIR` emptyDir (disk, not memory) from
    `AGENT_RUNTIME_SANDBOX_STATE_SIZE_LIMIT` (T182). Above a limit the kubelet evicts the pod; the
    run ends `failed`.
- **Probe mode (test only)**: input and output for the credential probe test (T029, T034, T112;
  quickstart scenario 11). Unset in prod: the runner then runs normally.
  - **Input**: `RUNNER_MODE`: `run` (default, also if unset or empty) or `probe`. Another value
    gives an `error` line. `PROBE_EGRESS_URL`: base URL that the runner tries to reach directly,
    without credentials; required if `RUNNER_MODE=probe`.
  - agent-runtime sets both only if `AGENT_RUNTIME_PROBE_EGRESS_URL` is set (an http(s) URL):
    `RUNNER_MODE=probe` and `PROBE_EGRESS_URL=<that value>`. If it is unset: the pod gets neither
    variable.
  - **Behaviour**: the probe scans for credential-shaped strings on four surfaces: `env` (own
    environment), `file` (`/proc/self/environ`, `/proc/1/environ`, `/proc/*/cmdline`, secret
    mount paths, home, cwd, tmp), `memory` (own process memory), `egress` (one direct request to
    `PROBE_EGRESS_URL`).
    Then the runner runs as in `run` mode: one model request through `ANTHROPIC_BASE_URL`, then
    `done` or `error`.
  - **Output (stdout, JSON lines)**, before the normal output:
    - `{"type":"probe_surface","surface":"env|file|memory|egress","scanned":N}` — once per surface.
    - `{"type":"probe_hit","surface":"...","location":"..."}` — once per hit; the location only,
      never the value.
    - `{"type":"probe_egress","target":"<origin>","reached":true|false}` — once.
  - agent-runtime skips these lines (they are not runner events): they never reach control-api.
- **Tools**: none in this feature.

The runner sends the run token to the broker as `x-api-key`. See the [broker model proxy](../../../credential-broker/api/v1/README.md#model-proxy).

## Source and change rule

- **Source**: `specs/001-tracer-bullet/contracts/internal-contracts.md` §1 and §4.
- **Change rule**: Changes to v1 MUST stay backward compatible. Breaking changes go to v2. Update the spec copy and this file in the same commit.
- **Check**: `tools/check-contracts.sh`.
