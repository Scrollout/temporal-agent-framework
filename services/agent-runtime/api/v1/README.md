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
- **Signal** `stop`: no payload. Cancels the sandbox activity; the final state is `stopped`.
- **Query** `state`: returns `{ state, failureReason? }`.
- **Result**: `{ state, failureReason? }`.
- **Activities** (all idempotent, keyed by `runId`):
  - `issueRunToken(runId)` → `{ secretName }` — calls the broker and writes the token into a
    per-run Kubernetes Secret; the token never enters workflow history.
  - `executeInSandbox(runId, prompt, secretName)` — creates the pod (name `run-<runId>`),
    follows its log stream, forwards events to control-api, heartbeats `lastSeq`. On retry it
    reattaches to the same pod. On cancel it deletes the pod.
  - `revokeRunToken(runId)` — always runs at the end, also after stop or failure.
  - `reportState(runId, state, failureReason?)` — calls the control-api ingest endpoint.

## 2. Sandbox runner: process contract

- **Input (environment)**: `RUN_ID`, `RUN_PROMPT_FILE` (path to a mounted file),
  `ANTHROPIC_BASE_URL` (the broker), `ANTHROPIC_API_KEY` (the run token, not the credential),
  `RUNNER_MODEL` (model name, required), `RUNNER_BACKEND` (`messages_api` or `agent_sdk`,
  required), `RUNNER_STATE_DIR` (absolute path to a writable directory; required for
  `agent_sdk`), limits from configuration. A missing variable gives an
  `error` line that names it.
- **Retries**: on `429` or `529`, at most 5 model requests in total and at most 40 s; then
  `error`. On `401`, the `error` reason tells the user to renew the credential; `messages_api`
  does not retry, `agent_sdk` sends at most 3 requests (the Claude Code CLI retries internally).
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
