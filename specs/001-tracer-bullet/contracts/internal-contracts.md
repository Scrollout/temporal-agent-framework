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
  - `POST /internal/v1/run-tokens` body `{ runId }` → `201 { token, expiresAt }`.
  - `DELETE /internal/v1/run-tokens/{runId}` → `204` (idempotent).
  - Errors (all `application/problem+json`, body `{ title, status }`, never a token, credential,
    or SQL text): `400` invalid body or `runId` (blank, over 256 bytes), `409` concurrent issue
    for the same run (retry), `500` token generation or database failure.
  - Source: `services/credential-broker/api/v1/main.tsp` (emitted `openapi.yaml`).
  - Run tokens: `rtk_<base64url>` (prefix `rtk_`, then `A-Za-z0-9_-`, no padding), at least 32
    characters in total; the broker mints them in this shape so telemetry can redact them.
- **Model proxy** (caller: sandbox only, enforced by network policy):
  - Any path under `/` is forwarded to the upstream base URL from configuration.
  - The sandbox sends the run token as `x-api-key`. The broker checks it (exists, not expired,
    not revoked, under the request limit), removes it, adds the real credential, forwards, and
    writes a `CredentialUseRecord`.
  - Invalid token → `401` with a body that contains no credential data.
  - Responses (including streams) pass through unchanged.

## 4. Sandbox runner (owner: agent-runtime) — process contract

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
