# Dev environment: ArgoCD on k3s-apps

Dev runs on cluster `k3s-apps` (node `192.168.1.51`), in namespaces `platform`, `agents` and `agents-sandbox`.
ArgoCD on the same cluster syncs it from the branch. Destination: `https://kubernetes.default.svc`.
Test and prod are undeployed (`../test/README.md`, `../prod/README.md`).

Until 2026-12-10, dev ran on k3s in the WSL2 distro `k3s-dev`, applied by hand.
That distro is removed. Its steps and records are in the git history of this file (commit `3f6e857`).
Decision: ADR-0019 (`knowledge/architecture/decisions/adr-0019-dev-on-k3s-apps-via-argocd.md`).

Status legend: **[verified]** = run end to end on k3s-apps (2026-12-10).

## Files

- `argocd-application.yaml`: platform Applications `postgres-dev`, `temporal-dev`, `otel-collector-dev`, `network-dev`.
  Two Applications for PostgreSQL and Temporal: ArgoCD runs the chart's schema hook before all other resources of the same Application.
- `argocd-services.yaml`: service Applications `agents-dev`, `credential-broker-dev`, `control-api-dev`, `agent-runtime-dev`, `ui-dev`.
- `apply-application.sh`: fills the placeholders and applies both files to the ArgoCD cluster.
- `kustomization.yaml`: PostgreSQL = `../base` (5 GiB `local-path` PVC).
- `temporal-values.yaml`: Temporal Helm values on top of `../base/temporal-values.yaml`. `numHistoryShards` is 4 (fixed after install).
- `versions.env`: chart pins. The Applications repeat them; `../base/check-pins.sh` checks dev, test and prod.
- `network/`: NetworkPolicies (`../base/network`), the mock model policy, the LAN edges (`edge.yaml`), and the API server address.
  Change the address: edit the `value` in `network/kustomization.yaml` (check: `kubectl get endpoints kubernetes -n default`).
- `agents/`: default ServiceAccounts with the pull Secret `ghcr-pull`, and the test-only mock model (dev and test only).
- `kata-check-pod.yaml`: a pod with runtime class `kata-qemu-runtime-rs` to check Kata.

## Credential model

- The broker credential is the developer's own subscription token (`BROKER_CREDENTIAL_KIND=subscription_token`).
  Dev only: the constitution and ADR-0002 allow it nowhere else.
- The broker upstream is the test-only mock model by default. The live model is opt-in: set `BROKER_UPSTREAM_BASE_URL=https://api.anthropic.com`.
- The runner backend is the Claude Agent SDK (`AGENT_RUNTIME_RUNNER_BACKEND=agent_sdk`, ADR-0015).

## Access (LAN only)

- UI: `http://192.168.1.51:30881`. control-api: `http://192.168.1.51:30880` (NodePort Services in `network/edge.yaml`).
- Policy `edge-lan-ingress` admits only `192.168.1.0/24` on port 8080. `externalTrafficPolicy: Local` keeps the client address.
- The UI calls the control-api edge (`config.json` `apiBaseUrl`). control-api allows the UI origin (CORS).
- No public exposure: the app has no sign-in (FR-017). No Ingress or IngressRoute: `network/access.yaml` empties `edge-ingress`, so Traefik cannot reach control-api or ui.
- `/internal/v1` has no edge (port 8081). Through NodePort 30880 it answers 404.
- `kubectl port-forward` bypasses NetworkPolicy and also works.

## One-time setup

1. Secrets on k3s-apps (never in git, never printed):
   - `deploy/environments/base/create-postgres-secret.sh` with `KUBECONFIG=<file> KUBE_CONTEXT=k3s-apps`.
     It creates `platform/postgres-credentials` and the four `agents/<svc>-db-{migrate,app}` Secrets.
   - `kubectl --context k3s-apps create ns agents-sandbox` (the script creates `platform` and `agents`).
   - `ghcr-pull` (type `docker-registry`) in `agents` and `agents-sandbox`: a classic PAT with only `read:packages`.
   - `services/control-api/deploy/create-ingest-secret.sh --context k3s-apps --namespace agents`.
   - `services/credential-broker/deploy/create-credential-secret.sh --context k3s-apps --namespace agents --kind subscription_token --allow-subscription-token --file <file>`.
     For the mock model, a random value is enough.
2. Apply the Applications:

   ```bash
   export REPO_URL=git@github.com:Scrollout/temporal-agent-framework.git   # SSH: ArgoCD reads it with the deploy key
   export TARGET_REVISION=main
   KUBE_CONTEXT=k3s-apps deploy/environments/dev/apply-application.sh
   ```

3. Create the Temporal namespace as soon as `temporal-dev` is Healthy:

   ```bash
   kubectl --context k3s-apps -n platform exec deploy/temporal-admintools -- \
     temporal operator namespace create -n default --retention 72h
   kubectl --context k3s-apps -n platform exec deploy/temporal-admintools -- temporal operator cluster health   # SERVING
   ```

4. No worker restart is needed (T208). agent-runtime waits about 30 s for the namespace.
   If the namespace is still missing, the worker exits 1 and the kubelet restarts it with back-off.
5. If a migrate Job pod shows `ImagePullBackOff` with "anonymous token": delete the pod.
   On a fresh namespace, the PreSync Job can start before `agents-dev` adds `ghcr-pull` to the default ServiceAccount.

## Deploy

1. CI (push to `main`) publishes the artifact `image-digests`.
2. Run `tools/promote.sh dev <ci-run-id>`. Use the CI run of test: dev and test then name the same digests (SC-007).
   The runner digest goes into `AGENT_RUNTIME_SANDBOX_IMAGE` of the agent-runtime overlay.
3. Commit and push to the branch that the dev Applications track. ArgoCD syncs.
4. Check: all nine Applications Synced and Healthy:
   `kubectl --context k3s-apps -n argocd get applications.argoproj.io`.
5. Check the digests:
   `kubectl --context k3s-apps -n agents get pods -o jsonpath='{range .items[*]}{.status.containerStatuses[0].imageID}{"\n"}{end}'`.
6. Run the dev runtime checks of spec 002 (FR-022a). `tools/promote.sh dev` prints the command:
   `task verify:runtime -- --context k3s-apps --environment dev`.
   It reads the invariant and health endpoints, runs `tools/e2e/us1_start_stream.sh`, and exports the histories of its runs.
   Then it validates the histories and checks that each ended run has a revoked token. It finishes in under 15 minutes.
   The histories stay in a temporary directory and are deleted. Results: `tools/verification/results/`.
   Exit 0: pass. Exit 1: a property failed; open an issue. Exit 3: environment error, e.g. undeployed.

Rollback: run `git revert` on the promotion commit, then push.

**Inner loop only (not an SC-007 record):** to try a local change before CI builds it, push the image to a registry the
cluster can pull from, and pin it in a local copy of the overlay. Apply that copy with `kubectl apply -k`.
ArgoCD self-heal reverts it at the next sync. Do not commit that pin.

## End-to-end checks

Put `$HOME/.cargo/bin` on `PATH`. Build the CLI once (`cd apps/cli && cargo build`) and set `E2E_CLI_BIN=<repo>/apps/cli/target/debug/cli`.
The mock model is test-only: never run these scripts against prod.

1. `tools/e2e/us1_start_stream.sh --context k3s-apps` (scenarios 2, 10, 11, 12; cluster credential probe; edge checks).
2. `tools/e2e/us2_stop.sh --context k3s-apps` (scenario 4, stop from the CLI).
3. `tools/e2e/us3_cli.sh --context k3s-apps` (scenario 5, CLI commands and exit codes).
4. `tools/e2e/us4_durability.sh --context k3s-apps` (scenario 8: worker restart by `kill`, `delete`, `rollout`).
5. `tools/e2e/telemetry_check.sh --context k3s-apps` (FR-016). It needs no other run at the same time.
6. Playwright in `apps/ui`, against the LAN UI edge. Port-forward `svc/mock-model` to `127.0.0.1:8089`, then run:

   ```bash
   E2E_UI_URL=http://192.168.1.51:30881 E2E_MOCK_MODEL_URL=http://127.0.0.1:8089 \
   E2E_CLI="<repo>/apps/cli/target/debug/cli --api-url http://192.168.1.51:30880" \
   E2E_RESTART_CMD="kubectl --context k3s-apps -n agents delete pod -l app.kubernetes.io/name=agent-runtime" \
   npx playwright test
   ```

After each step, check that no port-forward is left: `ps -eo comm,args | awk '$1=="kubectl"' | grep -c port-forward` → `0`.

## Reference result **[verified 2026-12-10]**

Images of CI run `48619654862` (promoted in commit `2a0b7fc`). Dev Applications at commit `9bb01e5`.

| Image | Digest |
| --- | --- |
| `ghcr.io/scrollout/control-api` | `sha256:63aa82417ef3f6f7536d041d986fcae5dacab90484b9c06014f26d98e1d36beb` |
| `ghcr.io/scrollout/agent-runtime` | `sha256:32ee8e290bcd443f2b987ca076ffd4a9ca370a3a4be662f4bda92f5bfc069e70` |
| `ghcr.io/scrollout/credential-broker` | `sha256:292e67cb8c926773c24183a50b71f59a7af9d5047780b2c913da2b64591858e7` |
| `ghcr.io/scrollout/ui` | `sha256:9fedfa0cbf02e70cd723249bbb2485b9b11841cc78572a1a9676d92d4e7461d0` |
| `ghcr.io/scrollout/mock-model` | `sha256:9c53d01676643ca0d0bb61bf2051fca45bf07082681643e0072efa4ab1f5e829` |
| `ghcr.io/scrollout/agent-runner` (sandbox) | `sha256:f5f54539786bc13c52fb27f44f76f698740de68117c2f774d03406de00645b0f` |

| Check | Result |
| --- | --- |
| Applications (9) | All Synced and Healthy |
| Temporal | `cluster health` SERVING; namespace `default`, retention 72h; 4 history shards |
| Pod `imageID` (5 Deployments, 2 migrate Jobs) | Each equals the digest above; runner image in the agent-runtime ConfigMap equals `agent-runner` |
| `us1_start_stream.sh --context k3s-apps` | 40 passed, 0 failed (1 min 56 s); `/internal/v1` through edge `192.168.1.51:30880` answers 404 |
| `us2_stop.sh` | 38 passed, 0 failed (39 s) |
| `us3_cli.sh` | 92 passed, 0 failed (54 s) |
| `us4_durability.sh` | 107 passed, 0 failed (4 min 35 s); retry after `kill` 34.0 s, `delete` 5.3 s, `rollout` 5.7 s |
| `telemetry_check.sh` | 8 passed, 0 failed (1 min 29 s) |
| Playwright, UI edge (`E2E_UI_URL=http://192.168.1.51:30881`) | 7 tests in 5 spec files: 7 passed, 0 failed (3.0 min) |

- The steps ran in the order of the table on the same stack. The port-forward check gave `0` after each step.
- The CLI was built from commit `9bb01e5`.
- First US1 run: runs never completed. Cause: agent-runtime started before the Temporal namespace existed (setup step 4). After the restart, all checks passed.

### Update: CI run `48641910108` (T208) **[verified 2026-12-10]**

Promoted in commit `99e510d`; ArgoCD synced it. Every pod imageID equals the new dev overlay digests
(e.g. agent-runtime `sha256:1756e65a2b25…`). `us1_start_stream.sh --context k3s-apps`: 40 passed, 0 failed.
The port-forward check gave `0`. The worker start path with a missing namespace is covered by unit tests only.

### Budgets on k3s-apps (T210) **[verified 2026-12-10]**

Same stack as above. Measure:
`task evals:measure -- --context k3s-apps --environment dev --node-exec "ssh -o BatchMode=yes 192.168.1.51 sudo --"`,
then `task evals:check -- --environment dev`: **pass**, 0 failures. Result: `tools/evals/results/dev-latest.json`.

| Measure | Result | Budget |
| --- | --- | --- |
| control-api idle memory / CPU | 8.6 MiB / 1.0 m | 24 MiB / 10 m |
| control-api time to first output (p90) | 7196 ms | 10200 ms |
| control-api stop latency (p90) | 28.4 ms | 500 ms |
| agent-runtime idle memory / CPU | 13.1 MiB / 1.0 m | 16 MiB / 10 m |
| agent-runtime memory per run (with the microVM) | 708.8 MiB | 880 MiB |
| credential-broker idle memory / CPU | 5.5 MiB / 0.2 m | 16 MiB / 10 m |

- The same `--node-exec` choice as the baseline is required. Without it, `check` fails on the method, not on a value.
- Let the stack settle for a few minutes after other runs. A measure that started right after another one gave
  idle CPU 41 m (control-api) and 24 m (agent-runtime): the event streams of the stopped runs still polled.

## Notes

- k3s-apps also runs ArgoCD, cert-manager, Headlamp and kata-system. Dev shares the node (8 CPU, about 15 GiB) with them.
- Node kernel: 7.0.0-38-generic, packages on hold (ADR-0012).
- The dev budget baseline (`tools/evals/results/dev-baseline.json`) was measured on k3s-dev. On 2026-12-10 the dev result
  on k3s-apps passed every budget of that baseline (below, T210). A new baseline for k3s-apps changes the budgets: see
  `tools/evals/README.md`, "Change a budget".
- During a rollout, the old pod shows `Completed` for 1 to 2 s, then the ReplicaSet deletes it. This is normal **[verified, T128]**.
