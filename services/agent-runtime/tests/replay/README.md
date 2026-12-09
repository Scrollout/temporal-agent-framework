# RunWorkflow replay histories

Harness: `run_workflow_replay.rs` (offline replay, no Temporal server).
Run: `cargo test --test run_workflow_replay`.

## Rules

- One file per story and case in `histories/`: `<story>-<case>.json`, lowercase, e.g. `us1-happy.json`, `us1-provider-failure.json`.
- Never edit or delete a committed history.
- If a workflow change breaks a history: add a versioning patch (`ctx.patched(...)` or the SDK equivalent). Do not change the history.
- Each story that changes the workflow adds its histories (e.g. T060 → `us3-stop.json`).
- A history MUST NOT contain `rtk_` or `sk-ant-` (plain or base64 payload). The harness fails if it does.

## Empty directory

`PENDING_T038` in the harness is `true` until T038. Zero histories pass only while it is `true`.
T038 records the first histories and sets it to `false`. After that, zero histories fail the test.

## Record a history

1. Run the T036 integration tests with a dev server, or start `temporal server start-dev`.
2. Run the workflow, e.g. `cargo test --test run_workflow` (mock activities) against a dev server that stays up.
3. Export: `temporal workflow show --workflow-id run-<id> --output json > tests/replay/histories/us1-happy.json`
4. Check the file: no `rtk_`, no `sk-ant-` (the harness checks too).
5. Commit it with the workflow change.
