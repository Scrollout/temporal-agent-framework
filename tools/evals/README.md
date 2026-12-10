# Evals: budget measurements (research R13)

The harness measures a deployed stack with the mock model. The rubric turns a baseline into the
budgets in each `service.yaml`. CI fails if a recorded result exceeds a budget.

Files:

- `evals.py`: `measure`, `budgets`, `check` (`python3 evals.py --help`).
- `RUBRIC.md`: measured value per budget, headroom, step, floor, gate rules.
- `results/dev-baseline.json`: the baseline of the budgets now in each `service.yaml`.
- `results/dev-latest.json`: the last recorded result. CI checks it (`task evals:ci`).
- `test_evals.py`: unit tests (no cluster).

## Measure

Prerequisites: the stack with the mock model (`deploy/environments/dev/README.md`), no running run,
`kubectl`, Python 3.11+. Give the context explicitly; the current context is never used.

```bash
task evals:measure -- --context <ctx> --environment dev \
  --node-exec "wsl.exe -d k3s-dev -u root --"     # optional: microVM RSS on the node
task evals:check
```

- Keep `--concurrent` (default 3) at or below the configured maximum of running runs.
- `--runs` (default 5) sets the runs per latency measure.
- A measure takes about 4 min. It stops every run it started and closes its port-forwards.
- Never run it against prod: it uses the mock model.

## Change a budget

1. Measure a new result, review it, and copy it to `results/dev-baseline.json`.
2. Run `task evals:budgets`. Commit the result files and the `service.yaml` changes together.

## Reference result (2026-12-10, dev, commit `270c207`)

| Measure | Value | Budget |
| --- | --- | --- |
| Idle memory (control-api / agent-runtime / credential-broker) | 18.3 / 12.1 / 10.0 MiB | 24 / 16 / 16 MiB |
| Idle CPU (same order) | 0.5 / 0.6 / 0.2 m | 10 / 10 / 10 m |
| Time to first output, p90 of 5 | 6746 ms (p50 6438 ms) | 10200 ms |
| Stop latency, p90 of 5 | 38 ms (no text after `stopped`: 5/5) | 500 ms |
| Memory per run, 3 runs | node delta 505.5 MiB; microVM RSS 700.5 MiB | 880 MiB |

- The time to first output is mostly the Kata pod start.
- The sandbox pod is gone about 11.5 s to 12.5 s after the stop (informational, not budgeted).
- The node has 8 CPU and 15.7 GiB. With 880 MiB per run, memory allows about 15 running runs.
