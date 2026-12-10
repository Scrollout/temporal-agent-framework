# Budget rubric (research R13)

The rubric turns a baseline measurement into the budgets in each `service.yaml`.
The code is `RUBRIC` and `budget_for()` in `evals.py`. Keep this file and the code in step.

## Measured value per budget

| Budget | Owner | Measured value |
| --- | --- | --- |
| `idle_memory_mib` | each service | Max working set of the service pod over the idle samples (metrics-server) |
| `idle_cpu_millicores` | each service | Max CPU of the service pod over the idle samples |
| `run_memory_mib` | agent-runtime | Memory per running run, with the microVM: the larger of (node memory with K runs − idle node memory) / K and the microVM process RSS per run (if `--node-exec` is set) |
| `time_to_first_output_ms` | control-api | p90 of `POST /v1/runs` → first `chunk` event (includes the Kata pod start) |
| `stop_latency_ms` | control-api | p90 of `POST /v1/runs/{id}/stop` → `stopped` state event |

The end-to-end latencies belong to control-api: the public API is where a user sees them.

## Budget from the measured value

Budget = measured × headroom, rounded up to the step. A budget is never below the floor.

| Kind | Headroom | Step | Floor |
| --- | --- | --- | --- |
| Memory (MiB) | 1.25 | 8 | 16 |
| CPU (millicores) | 2.0 | 5 | 10 |
| Latency (ms) | 1.5 | 100 | 500 |

The headroom is the tolerance. The floor covers metric resolution and noise (e.g. idle CPU below 1 m).

## Budgets per environment

Each environment has its own baseline: `results/<env>-baseline.json`.
Its budgets = this rubric applied to that baseline. The code is `rubric_budgets()` in `evals.py`.

- The reference environment is dev (`REFERENCE_ENVIRONMENT`).
- `service.yaml` holds the budgets of the reference environment: `task evals:budgets` writes them from `results/dev-baseline.json`.
- The other environments (e.g. test) have no budgets in `service.yaml`. Their budgets come from their own baseline only.
- Reason: node size, CPU, and the `--node-exec` choice differ per environment. A dev budget says nothing about a test result.
- `task evals:budgets` refuses a baseline of another environment.

## Gate

- `evals.py check` compares `results/<env>-latest.json` with the budgets of the same environment.
- A result above its budget is a regression beyond the tolerance. `evals.py check` exits 1.
- The check also fails in these cases:
  - The result or the baseline is of another environment (`meta.environment`).
  - The environment has no baseline.
  - The result and the baseline differ in the `--node-exec` choice.
  - Reference environment only: the `service.yaml` budgets differ from the rubric of its baseline.
- The gate compares a result with the budgets. It never changes a budget or a baseline.
- To change the budgets of an environment: measure, review the result, copy it to `results/<env>-baseline.json`.
  For dev: then run `task evals:budgets`. Commit the baseline and the `service.yaml` changes together.
- Measure the baseline and the gated result with the same method (same `--node-exec` choice, same environment).

Where the gate runs:

- Every push and pull request: `task evals:ci` checks each committed result (hosted runner, no cluster).
- After each promotion to test: `.github/workflows/evals-test.yml` measures the promoted build on k3s-ci and runs the gate (self-hosted runner, `README.md`).

## Rules

- Measure with the mock model only. Never measure against prod: `evals.py` refuses `--environment prod`.
- Measure an idle stack: no running run, no other load on the node.
- Record the environment, date, commit, and node size with each result (`meta` in the JSON).
