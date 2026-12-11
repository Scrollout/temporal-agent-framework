# Evals: budget measurements (research R13)

The harness measures a deployed stack with the mock model. The rubric turns a baseline into the
budgets of an environment. CI fails if a result exceeds a budget of its environment.

Files:

- `evals.py`: `measure`, `budgets`, `check`, `wait-deployed`, `gate` (`python3 evals.py --help`).
- `RUBRIC.md`: measured value per budget, headroom, step, floor, budgets per environment, gate rules.
- `results/<env>-baseline.json`: the baseline of an environment. Its budgets come from it.
- `results/<env>-latest.json`: the last recorded result of an environment. CI checks it (`task evals:ci`).
- `results/dev-baseline.json` also sets the budgets in each `service.yaml` (dev is the reference environment).
- `runner-rbac.yaml`: least-privilege access for the CI gate on test.
- `test_evals.py`: unit tests (no cluster).

## Measure

Prerequisites: the stack with the mock model (`deploy/environments/dev/README.md`), no running run,
`kubectl`, Python 3.11+. Give the context explicitly; the current context is never used.

```bash
task evals:measure -- --context <ctx> --environment dev \
  --node-exec "ssh <node> sudo --"     # optional: a command prefix that runs on the node (microVM RSS)
task evals:check -- --environment dev
```

- `measure` writes `results/<env>-latest.json`. `--environment` is required; `prod` is refused.
- `task evals:gate -- --context <ctx> --environment <env>` runs `measure`, then `check` of that environment.

- Keep `--concurrent` (default 3) at or below the configured maximum of running runs.
- `--runs` (default 5) sets the runs per latency measure.
- A measure takes about 4 min. It stops every run it started and closes its port-forwards.
- Never run it against prod: it uses the mock model.

## Change a budget

1. Measure a new result, review it, and copy it to `results/<env>-baseline.json`.
2. If env is dev: run `task evals:budgets`. Commit the result files and the `service.yaml` changes together.
3. If env is test: commit the baseline. The next gate uses it.

For test: take the result from the `evals-test-<sha>` artifact of a green gate run.

## CI gate on test

`.github/workflows/evals-test.yml` measures each build promoted to test and fails on a regression.

1. Trigger: a push to the tracked branch that changes a test overlay (`tools/promote.sh test`), or a manual run.
2. Job `evals-gate-test` runs only on a self-hosted runner with the labels `self-hosted` and `k3s-ci`.
3. `task evals:wait-deployed`: waits until each Deployment on k3s-ci runs the digest of its test overlay.
   It also checks the runner image in the agent-runtime ConfigMap. Limit: 20 min, then 60 s to settle.
4. `task evals:gate`: measures k3s-ci, then checks against `results/test-baseline.json`. Exit 1 fails the workflow.
5. The result is uploaded as the artifact `evals-test-<sha>`. The job never commits.
6. `tools/promote.sh prod` needs this job to pass for the same test digests (`deploy/environments/prod/README.md`).

- The context is always `--context k3s-ci`. The current kubectl context is never used.
- The job never measures prod: the workflow sets `--environment test`; `evals.py` refuses `prod`.
- No `pull_request` trigger: code from a pull request never runs on the runner.
- Keep other load off k3s-ci during the gate (e.g. e2e scripts). The measure takes about 4 min.
- The gate uses no `--node-exec` on test: the runner has no node shell. The test baseline uses the same method.

### One-time runner setup

Do this once. Nothing in the repository registers the runner or creates its credentials.

1. **Host**: a Linux machine that reaches the k3s-ci API server (e.g. `https://192.168.1.50:6443`).
   Install `kubectl`, `git`, `curl`, and Python 3.11+ with `venv` (the `python3.X-venv` package of the installed Python, e.g. `python3.14-venv`; without it the venv has no pip).
   The port-forwards go through the API server: the host needs no other port.
2. **Access on k3s-ci**: apply the least-privilege ServiceAccount `evals-gate` from an admin context:

   ```bash
   kubectl --context k3s-ci apply -f tools/evals/runner-rbac.yaml
   ```

   It grants: get Deployments, ConfigMaps, Services; get and list pods; port-forward in `agents`;
   list pods in `agents-sandbox`; list nodes and node and pod metrics. No write access to any object.
   For `task verify:runtime` (spec 002): exec into the pods of `platform` (`temporal-admintools`, to read workflow histories).
3. **Kubeconfig** with only the context `k3s-ci` and the `evals-gate` token.
   Build it on a workstation with an admin context, then copy it to the runner host:

   ```bash
   admin=k3s-ci    # the admin context on the workstation
   out=evals-k3s-ci.kubeconfig
   server=$(kubectl config view --context "$admin" --minify -o jsonpath='{.clusters[0].cluster.server}')
   kubectl --context "$admin" -n agents get secret evals-gate-token -o jsonpath='{.data.ca\.crt}' | base64 -d > ca.crt
   token=$(kubectl --context "$admin" -n agents get secret evals-gate-token -o jsonpath='{.data.token}' | base64 -d)
   kubectl --kubeconfig "$out" config set-cluster k3s-ci --server "$server" --certificate-authority ca.crt --embed-certs
   kubectl --kubeconfig "$out" config set-credentials evals-gate --token "$token"
   kubectl --kubeconfig "$out" config set-context k3s-ci --cluster k3s-ci --user evals-gate
   chmod 600 "$out"; rm ca.crt
   kubectl --kubeconfig "$out" --context k3s-ci -n agents get deployment control-api    # must work (get by name; no list)
   kubectl --kubeconfig "$out" --context k3s-ci -n agents get secrets        # must be Forbidden
   ```

   On the runner host: put the file at `~/.kube/evals-k3s-ci` of the runner user, mode 600.

4. **Register the runner** (repository level, not organization level):
   GitHub → repository Settings → Actions → Runners → New self-hosted runner (Linux, x64).
   Use the registration token that this page shows. It expires after one hour.

   ```bash
   ./config.sh --url https://github.com/<owner>/<repo> --token <registration-token> \
     --name k3s-ci-evals --labels k3s-ci --unattended
   echo "KUBECONFIG=$HOME/.kube/evals-k3s-ci" >> .env    # runner directory; read at start
   sudo ./svc.sh install "$USER" && sudo ./svc.sh start
   ```

   The runner adds the labels `self-hosted`, `Linux`, `X64` itself. The job needs `self-hosted` and `k3s-ci`.
5. **Tracked branch**: if the test Applications track a branch other than `main` (`TARGET_REVISION`
   of `deploy/environments/test/apply-application.sh`): add that branch to `on.push.branches` of
   `.github/workflows/evals-test.yml` and set the repository variable `TEST_TARGET_REVISION` to it.
   A push to another branch skips the job.
6. **Check**: Actions → evals-test → Run workflow on the tracked branch. The job must pass.

To revoke access: delete the Secret `agents/evals-gate-token` on k3s-ci, and remove the runner in GitHub.

## Reference result (2026-12-10, dev, commit `270c207`)

| Measure | Value | Budget |
| --- | --- | --- |
| Idle memory (control-api / agent-runtime / credential-broker) | 18.3 / 12.1 / 10.0 MiB | 24 / 16 / 16 MiB |
| Idle CPU (same order) | 0.5 / 0.6 / 0.2 m | 10 / 10 / 10 m |
| Time to first output, p90 of 5 | 6746 ms (p50 6438 ms) | 10200 ms |
| Stop latency, p90 of 5 | 38 ms (no text after `stopped`: 5/5) | 500 ms |
| Memory per run, 3 runs | node delta 505.5 MiB; microVM RSS 700.5 MiB | 880 MiB |

- The time to first output is mostly the Kata pod start.
- One warm-up run comes before the 5 counted runs (`--warmup-runs`, default 1). After a promotion, the first run pulls the new runner image (about 18 s on k3s-ci).
- The sandbox pod is gone about 11.5 s to 12.5 s after the stop (informational, not budgeted).
- The node has 8 CPU and 15.7 GiB. With 880 MiB per run, memory allows about 15 running runs.

## Test baseline (2026-12-10, k3s-ci, images of CI run `48531431979`, overlays at commit `64bef52`)

`results/test-baseline.json` is the first test result (`results/test-latest.json` of that date).
No `--node-exec`: the memory per run is the node delta only.

| Budget (test) | control-api | agent-runtime | credential-broker |
| --- | --- | --- | --- |
| Idle memory / CPU | 24 MiB / 10 m | 16 MiB / 10 m | 16 MiB / 10 m |
| Time to first output, p90 | 9400 ms | | |
| Stop latency, p90 | 500 ms | | |
| Memory per run | | 384 MiB | |
