# Internal Contracts: Tracer Bullet

Each contract is versioned. It becomes `services/<service>/api/v1/` in the owning service.

## 1. Temporal: run workflow (owner: agent-runtime)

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

## 2. Ingest API (owner: control-api; caller: agent-runtime) — internal network only

- `POST /internal/v1/runs/{id}/chunks` body `{ items: [{ seq, text }] }`
  → `204`. Duplicate `seq` values are ignored. After a final state → `409`.
- `POST /internal/v1/runs/{id}/state` body `{ state, failureReason? }` →
  `200 { state, failureReason? }`: the final state that control-api holds. A final state is
  written once; later calls change nothing and get the stored state (e.g. `stopped` from a user
  stop, not the reported `completed`). An older control-api answered `204` with no body; the
  caller then keeps the state it reported.
- Each request carries the header `X-Owner-Id` (the run's owner, from the workflow input);
  control-api sets it as `app.owner_id` for row-level security.
- Authentication: a service credential from configuration.

## 3. Broker API (owner: credential-broker)

- **Token API** (caller: agent-runtime, internal):
  - Listener: its own port (`BROKER_TOKEN_API_LISTEN_ADDR`), never the model proxy port. The
    network policy admits agent-runtime only on it; sandboxes never reach it. The token API has
    no caller authentication: the port split and the policy are its access control (T188).
    The token API port answers `404` to every other path; it never proxies.
  - `POST /internal/v1/run-tokens` body `{ runId }` → `201 { token, expiresAt }`.
  - `DELETE /internal/v1/run-tokens/{runId}` → `204` (idempotent).
  - Errors (all `application/problem+json`, body `{ title, status }`, never a token, credential,
    or SQL text): `400` invalid body or `runId` (blank, over 256 bytes), `409` concurrent issue
    for the same run (retry), `500` token generation or database failure.
  - Source: `services/credential-broker/api/v1/main.tsp` (emitted `openapi.yaml`).
  - Run tokens: `rtk_<base64url>` (prefix `rtk_`, then `A-Za-z0-9_-`, no padding), at least 32
    characters in total; the broker mints them in this shape so telemetry can redact them.
- **Model proxy** (caller: sandbox only, enforced by network policy):
  - Listener: `BROKER_LISTEN_ADDR`, the only broker port that sandboxes reach. It does not serve
    the token API: a request to `/internal/v1/run-tokens` there is a proxy request like any other
    (a run token is needed, and it never issues or revokes a token).
  - Any path under `/` is forwarded to the upstream base URL from configuration.
  - The sandbox sends the run token as `x-api-key`. The broker checks it (exists, not expired,
    not revoked, under the request limit), removes it, and writes a `CredentialUseRecord`
    before the credential leaves the broker. Then it adds the real credential and forwards.
  - Audit write fails → `503` with a fixed body, no forward, no credential data in the body.
  - Rejected run token (missing, unknown, expired, revoked, or at its request limit) → `403`
    with a fixed body, no forward, no credential data in the body:
    `{"type":"error","error":{"type":"permission_error","message":"Run token rejected: the run reached its request limit, or its token expired or was revoked"}}`.
    The runner matches this message (section 4). Not `401`: a run-token rejection is no
    credential fault.
  - Responses (including streams) pass through unchanged, also an upstream `401` (credential
    rejected) or `403`.

## 4. Sandbox runner (owner: agent-runtime) — process contract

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
- **Run-token rejection**: on the broker's `403` with the fixed run-token message (section 3),
  both backends write the reason "The run reached its model request limit or its access
  expired. Start a new run." They do not retry. The credential is fine: no "renew" reason.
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

## 5. CLI (owner: apps/cli)

| Command | Action | Output |
| --- | --- | --- |
| `<cli> run "<prompt>"` | start, then follow until a final state | text; exit 0 on `completed` |
| `<cli> list` | list runs, newest first | table |
| `<cli> follow <id>` | stream output from the start | text |
| `<cli> stop <id>` | stop | final state |
| `<cli> get <id>` | state and output so far | text |

- `--output json` on each command: JSON / JSON lines (FR-009).
- Stdout holds only results: the answer text, the table, the state, or the JSON lines.
- Text mode: status lines go to stderr, e.g. `run <id> started`, `state: running` (once), `state: completed`.
- `follow` reads the run first (`GET /v1/runs/{id}`), as the UI does: the event stream sends only the final state.
  - If the run is running: text mode prints `state: running` on stderr; JSON mode prints a `running` state line.
  - If the run is final: no extra output; the stream sends the final state.
- JSON lines of `run` and `follow` on stdout (one JSON object per line; key order is not fixed):
  - `{"type":"run",…Run}`: the started Run (`run` only, the first line).
  - `{"type":"chunk","seq":N,"text":"…"}`: one output chunk, once per `seq`, in `seq` order.
  - `{"type":"state","state":"…","failureReason"?}`: a state; the last line is the final state; `failureReason` only for `failed`.
- JSON body of the other commands on stdout (one line):
  - `list`: the RunPage of `GET /v1/runs`.
  - `stop`: the Run of `POST /v1/runs/{id}/stop`.
  - `get`: the Run of `GET /v1/runs/{id}` plus `output`, the text of all chunks so far.
- `stop` of an ended run: stderr says so in both formats.
- Errors go to stderr, one per command; the exit code is `1`.
  - Text mode: `error: <text>`.
  - `--output json`: one JSON line, e.g. `{"type":"error","status":429,"detail":"Too many running runs. Wait for one to end."}`.
  - `type`: always `"error"`.
  - `status`: the HTTP status of the API answer that caused the error, e.g. `404`, or the last `5xx` of the `follow` reconnects.
  - If no API answer caused the error (connection, lost stream, configuration): `status` is absent.
  - `detail`: the Problem `detail` (else its `title`), or the CLI text of the error.
  - Usage errors (bad command or flag): the argument parser text in both formats.
- The API base URL comes from configuration (environment or flag), never a default host name.
- Exit codes: `0` completed (also `list`, and `get` of a running run), `2` stopped, `3` failed, `1` usage, configuration, API, or connection error.
