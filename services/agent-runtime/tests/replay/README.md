# RunWorkflow replay histories

Harness: `run_workflow_replay.rs` (offline replay, no Temporal server).
Run: `cargo test --test run_workflow_replay`.

## Rules

- One file per story and case in `histories/`: `<story>-<case>.json`, lowercase, e.g. `us1-happy.json`, `us1-provider-failure.json`.
- Never edit or delete a committed history.
- If a workflow change breaks a history: add a versioning patch (`ctx.patched(...)` or the SDK equivalent). Do not change the history.
- Each story that changes the workflow adds its histories (e.g. T060 → `us2-stop-while-streaming.json`).
- A history MUST NOT contain `rtk_` or `sk-ant-` (plain or base64 payload). The harness fails if it does.

## Empty directory

`PENDING_T038` is `false` since T038. Zero histories fail the test.

## Record a history

Use the T036 integration tests with the recording switch (no separate `temporal` CLI step):

```bash
RECORD_HISTORY_DIR=$PWD/tests/replay/histories AGENT_RUNTIME_TEST_TEMPORAL=<path|download> \
  cargo test --test run_workflow
```

Each test writes `<case>.json` (`us1-happy`, `us1-provider-failure`, `us1-retries-exhausted`, `us1-issue-token-failure`, `us1-pod-deleted-after-retries`, `us1-pod-delete-failure`, `us1-report-state-retried`) via `WorkflowHistory::to_json`.
The first four histories have no `delete-sandbox-pod` patch marker (T118); the others have it.
`us1-report-state-retried` (T120): `reportState` succeeds after more attempts than the old limit of 5.
To record one case only: append the test name, e.g. `cargo test --test run_workflow -- exhausted_retries_delete_the_pod_before_revoke`.
US2 (T060): `cargo test --test stop` writes `us2-stop-while-streaming`, `us2-stop-before-sandbox` and `us2-stop-after-completion` with the same switch.
T124: `us2-stop-and-run-ended-in-one-task`: the stop signal and the end of `executeInSandbox` are in one workflow task; the run ends `stopped`.
T125: `us2-stop-stored-after-completion`: the `reportState` answer carries the stored state `stopped`; the result is `stopped`.
Both record with the same switch (`cargo test --test stop`).
T158: `us4-sandbox-errors-with-worker-loss-budget` (`cargo test --test run_workflow -- --exact the_retry_policy_leaves_room_for_worker_loss`) and `us4-worker-shutdowns` (`cargo test --test worker_shutdown -- --exact worker_shutdowns_beyond_the_sandbox_error_budget_do_not_fail_the_run`) have the `worker-loss-budget` patch marker; the older histories do not.
T167: `us4-execute-time-bound` (`cargo test --test run_workflow -- --exact the_total_time_of_execute_is_bounded`) has the `execute-time-bound` patch marker and the contract timeouts.
`us4-execute-time-limit-reached` (`cargo test --test execute_bound -- --exact a_stuck_run_ends_failed_within_the_bound`) uses the short timeouts of that test binary; replay compares commands, not timeout values.
Record only for new cases: never overwrite a committed history. Check the files for `rtk_` and `sk-ant-` (the harness checks too).
