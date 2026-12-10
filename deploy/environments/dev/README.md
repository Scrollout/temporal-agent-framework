# Dev environment: k3s in a dedicated WSL2 distro, with Kata

k3d does not work for Kata (see `specs/001-tracer-bullet/research.md`, R6): the k3d node has no systemd,
and kata-deploy 4.4.0 needs it. Use k3s in its own WSL2 distro (systemd, nested virtualization).

Status legend: **[verified]** = run end to end on the reference host (2026-12-08).

## Prerequisites

- Windows with WSL 3.0.5 or later, nested virtualization (`/dev/kvm` visible in WSL) **[verified]**.
- `kubectl` and `helm` on the host (or in the distro).
- A disk folder for the distro, e.g. `D:\WSL\k3s-dev` (`<disk-folder>`).

## 1. Create the distro **[verified]**

Run in PowerShell or from WSL (`wsl.exe`):

```bash
wsl.exe --install Ubuntu-26.04 --name k3s-dev --location '<disk-folder>' --no-launch
```

The disk is `<disk-folder>\ext4.vhdx`. Other distros are not changed.

## 2. Enable systemd and set the hostname **[verified]**

Ubuntu-26.04 has `[boot] systemd=true` by default. Check, then set the hostname:

```bash
wsl.exe -d k3s-dev -u root -- bash -lc 'cat /etc/wsl.conf; ps -p1 -o comm='
wsl.exe -d k3s-dev -u root -- bash -lc 'printf "\n[network]\nhostname=k3s-dev\n" >> /etc/wsl.conf'
wsl.exe --terminate k3s-dev
```

If `[boot] systemd=true` is missing: add it before the terminate.

## 3. Keep the distro running **[verified]**

WSL stops an idle distro, and k3s stops with it. Start this by hand before dev work and keep it
open (no autostart):

```bash
wsl.exe -d k3s-dev -u root -- sleep infinity    # e.g. in a background terminal
```

## 4. Install k3s **[verified]**

```bash
wsl.exe -d k3s-dev -u root -- bash -lc 'curl -sfL https://get.k3s.io -o /root/k3s-install.sh && INSTALL_K3S_VERSION=v1.36.5+k3s1 sh /root/k3s-install.sh'
```

Same version as the CI and apps clusters. Node is Ready in about 20 s.

## 5. Get the kubeconfig **[verified]**

Do not write `~/.kube/config`. Use a separate file:

```bash
export KUBECONFIG=<scratch-dir>/kc-k3s-dev
wsl.exe -d k3s-dev -u root -- cat /etc/rancher/k3s/k3s.yaml | tr -d '\0' > "$KUBECONFIG"
kubectl get nodes     # server is https://127.0.0.1:6443 (WSL distros share localhost)
```

## 6. Install kata-deploy 4.4.0 **[verified]**

```bash
helm install kata-deploy oci://ghcr.io/kata-containers/kata-deploy-charts/kata-deploy --version 4.4.0 \
  --namespace kata-system --create-namespace --set k8sDistribution=k3s --wait --timeout 8m
kubectl get runtimeclass kata-qemu-runtime-rs
```

If the install hangs because the distro stopped (release `pending-install`): run step 3, then
`helm uninstall kata-deploy -n kata-system`, `kubectl delete ns kata-system`, and install again.

## 7. Verify **[verified]**

```bash
kubectl apply -f deploy/environments/dev/kata-check-pod.yaml
kubectl wait --for=condition=Ready pod/kata-check --timeout=180s
kubectl exec kata-check -- uname -r   # MUST differ from the WSL kernel
kubectl delete pod kata-check
```

Reference result: pod Running 9 s after create; pod kernel `6.18.62`; WSL kernel `6.18.58.1-microsoft-standard-WSL2`.

## Platform: PostgreSQL 16.6 + Temporal 1.32.3 **[verified]**

Files: `versions.env` (pins), `kustomization.yaml` (uses `../base`), `temporal-values.yaml` (on top of `../base/temporal-values.yaml`), `install.sh`, `uninstall.sh`.
Shared with test and prod, in `../base`: `postgres.yaml`, the PostgreSQL image pin, `create-postgres-secret.sh`, common Temporal values.

- PostgreSQL: one StatefulSet (`postgres:16.6`, 5 GiB local-path PVC) in namespace `platform`.
  Databases `temporal`, `temporal_visibility`, `control_api`, `credential_broker`; one role per database.
- OpenTelemetry Collector: official Helm chart (`OTEL_COLLECTOR_CHART_VERSION` in `versions.env`), values `../base/otel-collector-values.yaml`; OTLP/HTTP on `otel-collector.platform.svc.cluster.local:4318`, `debug` exporter, no backend (R15). Read spans: `kubectl -n platform logs deploy/otel-collector`.
- Temporal: official Helm chart 1.9.0 (server 1.32.3), PostgreSQL for persistence and visibility, UI on.
  No Cassandra, OpenSearch, Prometheus or Grafana. `numHistoryShards` is 4 (dev only, fixed after install).
- Passwords: `../base/create-postgres-secret.sh` (called by `install.sh`) generates Secret `postgres-credentials` on first run. Never in git.
- Network policies: `network/` (uses `../base/network`) creates namespaces `agents` and `agents-sandbox` with default-deny policies. `install.sh` applies them after the platform and sets the API server address from `kubectl get endpoints kubernetes` (the WSL IP changes; nothing hardcoded). `uninstall.sh` removes them.
  `kubectl port-forward` bypasses NetworkPolicy.

Install (idempotent; run step 3 first):

```bash
export KUBECONFIG=<scratch-dir>/kc-k3s-dev
deploy/environments/dev/install.sh
```

Verify:

```bash
kubectl -n platform get pods
kubectl -n platform exec deploy/temporal-admintools -- temporal operator cluster health   # SERVING
kubectl -n platform exec deploy/temporal-admintools -- temporal operator namespace list   # has `default`
kubectl -n platform port-forward svc/temporal-web 8080:8080 &  curl -s localhost:8080/healthz
```

Reach Temporal from another WSL distro: `k3s-dev` shares localhost. Port-forward with
`kubectl -n platform port-forward svc/temporal-frontend 7233:7233` (gRPC) or `svc/temporal-web 8080:8080` (UI).
In-cluster address: `temporal-frontend.platform.svc.cluster.local:7233`.

Uninstall: `deploy/environments/dev/uninstall.sh` (keeps data). `DELETE_DATA=1 .../uninstall.sh` also deletes
the PVC, the Secret and the namespace.

Reference memory (2026-12-08): pods use about 240 MiB in total (`kubectl top`; metrics-server is on).

## Services, mock model and end-to-end tests (US1–US4, Playwright) **[verified]**

Dev and test only. Prod never gets the mock model (it records credentials).

Dev runs the CI images from `ghcr.io/scrollout/<name>`, as test does (SC-007, Constitution VIII).

1. Promote: `tools/promote.sh dev <ci-run-id>` writes the CI digests into the dev overlays and
   `agents/kustomization.yaml` (mock model). Use the CI run of test: dev and test then name the same digests.
   The runner digest (`agent-runner`) goes into `AGENT_RUNTIME_SANDBOX_IMAGE` of the agent-runtime overlay.
2. Create the Secrets (never in git):
   - `ghcr-pull` (type `docker-registry`) in `agents` and `agents-sandbox`: a classic PAT with only `read:packages`.
     For each namespace, run:
     `kubectl --context <ctx> -n <ns> create secret docker-registry ghcr-pull --docker-server=ghcr.io --docker-username=<user> --docker-password=<pat>`.
   - `services/control-api/deploy/create-ingest-secret.sh` and
     `services/credential-broker/deploy/create-credential-secret.sh` (a random dummy value is enough for the mock model).
3. Apply `deploy/environments/dev/agents` first: default ServiceAccounts with `ghcr-pull`, and the mock model (dev and test only).
   Then apply the dev overlays (`services/*/deploy/overlays/dev`, `apps/ui/deploy/overlays/dev`) with `kubectl apply -k`.
   The agent-runtime overlay adds `ghcr-pull` to its own ServiceAccount. Sandbox pods use the default ServiceAccount.
   Check the digests: `kubectl --context <ctx> -n agents get pods -o jsonpath='{range .items[*]}{.status.containerStatuses[0].imageID}{"\n"}{end}'`.

**Inner loop only (not the SC-007 record):** to try a local change before CI builds it, build the image from its
`Containerfile` (the Rust builds need `--secret id=gh_token,src=<token-file>`). Import it into k3s without a registry:
`docker save <image> | wsl.exe -d k3s-dev -u root -- k3s ctr images import -`. Pin it in a local copy of the overlay.
Do not commit that pin. Do not record such a run as the dev record. Restore the promoted digests after the test.

**Reference result, CI images (T189, SC-007) [verified 2026-12-10]:** images of CI run `48578016966` (commit `1b3c9d5`),
overlays at commit `1fabedf`, stack checked at commit `5de7bfb`.
These are the digests of the test record (`deploy/environments/test/README.md`, "Services").

| Image | Digest |
| --- | --- |
| `ghcr.io/scrollout/control-api` | `sha256:d12687f7e5b640f7b9745bd6fd4f965962ce5d5cd7dadcd113b203cb8a6efda5` |
| `ghcr.io/scrollout/agent-runtime` | `sha256:c71fa720ca368b886d24323bbe271eab4c95130c38106d4ce1b08319b1f8ae51` |
| `ghcr.io/scrollout/credential-broker` | `sha256:957b8014603382cb228980b4f0766316bcd3edcee17e159bb23137b37e8eba9c` |
| `ghcr.io/scrollout/ui` | `sha256:e950ee07d8b9a865e84b44f762fd2b5371ec9e612854297bf0f6f333023b39a4` |
| `ghcr.io/scrollout/mock-model` | `sha256:86b104e66450cbdec2907327d519bc50c4b1d628de627a152034bf5a4cb21b8e` |
| `ghcr.io/scrollout/agent-runner` (sandbox) | `sha256:e5a31d6cd56e83f0c0bee499bb8279a63d88b79f7830bf7ec7f518db7bf6aa54` |

| Check | Result |
| --- | --- |
| Pod `imageID` (5 Deployments, 2 migrate Jobs) | Each equals the ghcr digest above |
| Sandbox pod of a run | `imageID` = the `agent-runner` digest above |
| `us1_start_stream.sh --context k3s-dev` | 38 passed, 0 failed (1 min 54 s); edge check skipped (dev has no edge Service) |
| `us2_stop.sh` | 38 passed, 0 failed (38 s) |
| `us3_cli.sh` | 92 passed, 0 failed (49 s) |
| `us4_durability.sh` | 107 passed, 0 failed (4 min 28 s); retry after `kill` 32.9 s, `delete` 5.4 s, `rollout` 5.5 s |
| `telemetry_check.sh` | 8 passed, 0 failed (1 min 28 s) |
| Playwright, 7 tests in 5 spec files (env of step 5) | 7 passed, 0 failed (2.9 min) |

- The steps ran in the order of the table on the same stack.
- The port-forward check gave `0` after each step. Count only `k3s-dev` port-forwards: the evals gate runner on the same host opens `k3s-ci` port-forwards.
- The CLI was built from commit `1b3c9d5` (`E2E_CLI_BIN`, `E2E_CLI`).
- The base network policies changed (T188, T190): apply `network/` again as `install.sh` does, before the overlays.
- `us1_start_stream.sh` needs `cargo` on `PATH` (cluster credential probe). Without it, the probe check fails.
- The images contain T176–T198 (Phase 30 and 31). `5de7bfb` changed no image input (T189 network fix).

Earlier record (T169): images of CI run `48531431979`, overlays at commit `03e7255`, same checks, all passed (US1 37 checks).

Reference records below up to "Quickstart run" used local builds (`localdev/*`), before T169. They do not show SC-007.

4. Run `tools/e2e/us1_start_stream.sh --context <ctx>`. Reference result (2026-12-10, commit `40e3af6`): 37 passed, 0 failed, exit 0 (2 min 57 s).
   The script also runs the cluster credential probe (`services/credential-broker/tests/security/credential_probe.rs`).
   The probe test sets a random canary as the broker credential, sets `AGENT_RUNTIME_PROBE_EGRESS_URL` on the agent-runtime
   Deployment (sandbox pods then start in runner probe mode), runs one probe run, and restores both. It needs the OpenTelemetry
   Collector (`install.sh` installs it), `cargo`, and `node`. Never set `AGENT_RUNTIME_PROBE_EGRESS_URL` in prod.
   Run `tools/e2e/us2_stop.sh --context <ctx>` for stop (US2): scenario 4 and stop of a streaming run.
   The CLI stops the streaming run; a `cli follow` of the run exits 2. `curl` checks the HTTP details.
   The script builds `apps/cli` with `cargo` (or set `E2E_CLI_BIN`).
   Reference result (2026-12-10, commit `40e3af6`): 38 passed, 0 failed, exit 0 (45 s).
   Run `tools/e2e/us3_cli.sh --context <ctx>` for the CLI (US3): scenario 5 and the CLI commands `run`, `list`, `follow`,
   `stop`, `get` with their exit codes. The script builds `apps/cli` with `cargo` (or set `E2E_CLI_BIN`).
   Reference result (2026-12-10, commit `40e3af6`): 92 passed, 0 failed, exit 0 (56 s).
   Run `tools/e2e/us4_durability.sh --context <ctx>` for durability (US4): scenario 8, restart of the worker during a run.
   The script restarts the agent-runtime worker in three modes, in sequence: `kill`, `delete`, `rollout`.
   All three modes take the retry path: the retry reattaches to the same sandbox pod and continues after `lastSeq`.
   `kill` force-deletes the worker pods (a crash). The retry starts after the heartbeat timeout (30 s).
   `delete` and `rollout` send SIGTERM. The worker waits at most `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` (5 s).
   Then the activity fails retryable (`WorkerShutdown`) and the retry starts at once on the new worker.
   `terminationGracePeriodSeconds` is 30 (5 s grace + 15 s telemetry flush + slack).
   The answer lasts about 75 s, longer than the heartbeat timeout. So live text streams after the retry starts.
   For `delete` and `rollout`, the script checks that the retry starts 4 s to 20 s after the SIGTERM.
   A retry after the heartbeat timeout starts about 34 s or more after the SIGTERM.
   Last, the script stops a streaming run with `cli stop`. No `run-<id>` pod remains after the state `stopped`.
   The script needs rights to delete pods and restart the Deployment.
   Reference result (2026-12-10, commit `5c7a53d`): 107 passed, 0 failed, exit 0 (4 min 39 s).
   `kill`: attempt 2, retry 33.1 s after the kill. `delete`: attempt 2, retry 5.7 s after the SIGTERM.
   `rollout`: attempt 2, retry 6.0 s after the SIGTERM. Each mode: one sandbox pod UID, one model request.
   The history of the `kill` run has the patch marker `execute-time-bound` (`temporal workflow show`).
   Its `executeInSandbox` has a schedule-to-close timeout of 3600 s (T167).
   The port-forward check gives `0` after the script.
   This run used a clean `git worktree` of commit `5c7a53d`, with the CLI built from it (`E2E_CLI_BIN`).
   Only the `agent-runtime` image was rebuilt: `localdev/agent-runtime:5c7a53d`.
   Up to `5c7a53d`, only `agent-runtime` code changed (`internal/workflows/run.rs`, `git diff --stat 40e3af6 5c7a53d`).
   The other images are unchanged since `40e3af6`. The US1–US3 and UI records stay at `40e3af6`.
   Earlier reference result (2026-12-10, commit `40e3af6`): 107 passed, 0 failed, exit 0 (4 min 38 s).
   `kill`: attempt 2, retry 33.0 s after the kill. `delete`: attempt 2, retry 5.6 s after the SIGTERM.
   `rollout`: attempt 2, retry 5.3 s after the SIGTERM. Each mode: one sandbox pod UID, one model request.
   The four scripts ran in sequence on the same stack (`us4_durability.sh` first, then US1, US2, US3).
   Each script ran from a clean `git worktree` of commit `40e3af6` (no local changes).
   The CLI was built from the same checkout (`E2E_CLI_BIN`).
   The `agent-runner`, `control-api` and `ui` images were built from the same checkout.
   Tags: `localdev/<svc>:40e3af6`. The `agent-runtime` image was `localdev/agent-runtime:40e3af6` for these runs.
   It is now `localdev/agent-runtime:5c7a53d` (the `us4_durability.sh` record at `5c7a53d` above). The dev overlays of `40e3af6` were applied, with the image pins replaced.
   The runner image is referenced by digest (`localdev/agent-runner@sha256:adfaf212…`).
   The `credential-broker` image is from commit `b1999cc` (`localdev/credential-broker:b1999cc`).
   Up to `40e3af6`, only a comment in its `service.yaml` changed; the image does not contain that file.
   The `mock-model` image is `localdev/mock-model:dev`. Its files equal `tools/e2e/mock-model/src` and
   `package.json` of `40e3af6` (unchanged since `7c04eb6`).
   Earlier records credited `us4_durability.sh` to `9b89654`, but its `sigterm_ms` and `retry_bound` checks
   first appear in `726ff31`. This record replaces them (T163).
   Each script stops its port-forwards (T129). Check after each script:
   `ps -eo comm,args | awk '$1=="kubectl"' | grep -c port-forward` → `0`.
   Reference result (2026-12-10, commit `40e3af6`): 0 after each of the four scripts.
5. Run the UI browser test against the dev stack. Port-forward `svc/ui` to `8081`, `svc/control-api` to `8080`, and
   `svc/mock-model` to `8089` (the UI config and the CORS setting of the dev overlays use these ports), then run in `apps/ui`:
   `E2E_UI_URL=http://localhost:8081 E2E_MOCK_MODEL_URL=http://127.0.0.1:8089 npx playwright test`.
   Reference result (2026-12-10, commit `40e3af6`): `start_stream.spec.ts` and `stop.spec.ts` 2 tests passed in the full run below (11.4 s, 12.9 s).
   `cross_client.spec.ts` (scenarios 6 and 7) also needs the CLI: build `apps/cli` (`cargo build`), then add
   `E2E_CLI="<repo>/apps/cli/target/debug/cli --api-url http://127.0.0.1:8080"`.
   `reconnect.spec.ts` (scenario 9) reloads the run view during a run. The text so far and the live text continue.
   `worker_restart.spec.ts` (scenario 8 in the UI) restarts the worker while the run view is open.
   The view must show `completed` and the whole text once. It needs the restart command, e.g.
   `E2E_RESTART_CMD="kubectl --context <ctx> -n agents delete pod -l app.kubernetes.io/name=agent-runtime"`.
   If `E2E_RESTART_CMD` is not set: the test is skipped with a message.
   Reference result (2026-12-10, commit `40e3af6`): 7 tests in 5 spec files, 7 passed, 0 failed (2.9 min), exit 0.
   `cross_client.spec.ts` 3 passed (scenario 6 CLI → UI 9.4 s, scenario 6 UI → CLI 10.0 s, scenario 7 8.5 s).
   `reconnect.spec.ts` 1 passed (scenario 9, 37.3 s), `start_stream.spec.ts` 1, `stop.spec.ts` 1.
   `worker_restart.spec.ts` 1 passed (scenario 8 in the UI, 1.3 min), with the `delete pod` command above.
   Its `executeInSandbox` ended on attempt 2 (`temporal workflow show`): the retry path ran.
   The run used the same stack, checkout and CLI as step 4, after the four scripts.
   After the run, stop the three port-forwards. The port-forward check gives `0` (2026-12-10, commit `40e3af6`).

## Quickstart run (T087) **[verified]**

`specs/001-tracer-bullet/quickstart.md` end to end, 2026-12-10, clean `git worktree` of commit `35623a2`.
The stack and images are the ones of the section above; no service code changed up to `35623a2`.
The CLI was built from the same checkout (`E2E_CLI_BIN`).

| Step | Covers (quickstart) | Result |
| --- | --- | --- |
| Kata check pod (§1.2) | R6 | Ready; pod kernel `6.18.62`, WSL kernel `6.18.58.1-microsoft-standard-WSL2` |
| `us4_durability.sh` | scenario 8 | 107 passed, 0 failed (4 min 42 s); retry after `kill` 32.0 s, `delete` 5.9 s, `rollout` 5.3 s |
| `us1_start_stream.sh` | scenarios 2, 10, 11, 12 | 37 passed, 0 failed (3 min 6 s) |
| `us2_stop.sh` | scenario 4, stop from the CLI | 38 passed, 0 failed (48 s) |
| `us3_cli.sh` | scenario 5, CLI commands | 92 passed, 0 failed (58 s) |
| `telemetry_check.sh` | FR-016, T083 | 8 passed, 0 failed (1 min 28 s) |
| Playwright, 7 tests in 5 spec files | scenarios 1, 3, 6 (both directions), 7, 8 (UI), 9 | 7 passed, 0 failed (2.9 min) |
| `tools/evals/evals.py measure` | budgets (R13) | `task evals:check`: all results within the budgets (`tools/evals/results/dev-latest.json`) |

- The steps ran in the order of the table on the same stack.
- The port-forward check gave `0` after each step.
- Run the telemetry check: `tools/e2e/telemetry_check.sh --context <ctx>`. It needs no other run at the same time.
- Run the evals: `task evals:measure -- --context <ctx> --environment dev --node-exec "wsl.exe -d k3s-dev -u root --"`.

## Stop and remove

```bash
wsl.exe --terminate k3s-dev     # stop (disk kept)
wsl.exe --unregister k3s-dev    # DELETE the distro and its disk
```

## Notes

- The distro shares the WSL VM memory with other distros (15 GiB total on the reference host).
  `.wslconfig` is not changed by this recipe.
- k3d + Kata fails on rootless and rootful Docker (no systemd) **[tested, fails]**.
- During a rollout, the old pod shows `Completed` for 1 to 2 s, then the ReplicaSet deletes it.
  The service drained on SIGTERM and exited 0. This is normal **[verified, T128]**.
- After `wsl.exe --terminate k3s-dev`, the pods restart in place (RESTARTS + 1). No pod stays `Completed`.
  agent-runtime can restart twice, because Temporal starts later **[verified, T128]**.

## Fallback: Hyper-V (or KVM/libvirt) VM **[unverified]**

If the WSL distro is not usable: create a VM with nested virtualization, then run steps 4 and 6 to 7
inside it (`INSTALL_K3S_VERSION=v1.36.5+k3s1`, same kata-deploy command). Copy
`/etc/rancher/k3s/k3s.yaml` to the host and replace the server address with the VM address.
