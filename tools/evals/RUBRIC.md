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

## Gate

- A result above its budget is a regression beyond the tolerance. `evals.py check` exits 1.
- The gate compares a result with the budgets. It never changes a budget.
- To change a budget: measure a new baseline, review it, then run `task evals:budgets`.
- Measure the baseline and the gated result with the same method (same `--node-exec` choice, same environment).

## Rules

- Measure with the mock model only. Never measure against prod.
- Measure an idle stack: no running run, no other load on the node.
- Record the environment, date, commit, and node size with each result (`meta` in the JSON).
