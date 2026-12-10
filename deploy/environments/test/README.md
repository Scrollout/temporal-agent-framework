# test platform: PostgreSQL 16.6 + Temporal 1.32.3

> **Undeployed on 2026-12-10.** The owner decided to undeploy test; dev moved to ArgoCD on k3s-apps (`../dev/README.md`).
> ArgoCD Applications `*-test` deleted with cascade; namespaces `agents`, `agents-sandbox`, `platform` deleted on k3s-ci, PVC data included.
> Kept: the files here, the test overlays, `tools/promote.sh test`, `.github/workflows/evals-test.yml`, the ArgoCD cluster Secret `argocd/cluster-k3s-ci`.
> While undeployed: a promotion to test starts the `evals-test` gate, which cannot pass (no stack). So `tools/promote.sh prod` gets no new gate.
>
> Redeploy:
> 1. Create the Secrets on k3s-ci: Steps, item 1, and Services, item 4. The ingest key and the database passwords are new random values.
> 2. Run `deploy/environments/test/apply-application.sh` (Steps, item 2). Wait for Synced and Healthy.
> 3. Create the Temporal namespace (Steps, item 3), then run `kubectl --context k3s-ci -n agents rollout restart deploy/agent-runtime`.
> 4. Recreate the evals gate access in `agents` (`tools/evals/runner-rbac.yaml`, `tools/evals/README.md`, "CI gate on test").
>    The ClusterRoleBinding `evals-gate` stayed on k3s-ci; the ServiceAccount and token Secret were deleted with `agents`.
> 5. Check the digests and run the e2e scripts (Services, reference result).

Target: test (cluster `k3s-ci`). **[unverified]**: written and checked offline only. The clusters were stopped when this was written;
nothing was applied there.

## Files

- `kustomization.yaml`: PostgreSQL = `../base` + patches (storage, resources).
- `temporal-values.yaml`: Temporal Helm values on top of `../base/temporal-values.yaml`.
- `argocd-application.yaml`: ArgoCD Applications `postgres-test` (Kustomize path) and `temporal-test` (Helm chart 1.9.0 + values ref, sync retry). Two Applications: ArgoCD runs the chart's schema hook before all other resources of the same Application.
- `argocd-application.yaml` also holds `otel-collector-test` (OpenTelemetry Collector chart 0.184.3, values `../base/otel-collector-values.yaml`; R15: OTLP/HTTP 4318, `debug` exporter, no backend). Read spans: `kubectl -n platform logs deploy/otel-collector`.
- `network/`: NetworkPolicies for `agents` and `agents-sandbox` (base: `../base/network`). Patches the Kubernetes API server address for agent-runtime egress.
  Change it: edit the `value` in `network/kustomization.yaml` (check: `kubectl get endpoints kubernetes -n default`). `kubectl port-forward` bypasses NetworkPolicy.
- `apply-application.sh`: fills the placeholders and applies the Applications. Application `network-test` applies `network/` with the platform.

Pins: PostgreSQL in `../base/kustomization.yaml`; chart version in `argocd-application.yaml` and `../dev/versions.env`.
Check: `../base/check-pins.sh`.

## Choices

- `numHistoryShards: 128`. Fixed after first install. Room to run more history pods later without a data
  migration; small cost on one pod. Same value in test and prod: test shows prod behaviour. Dev uses 4.
- Storage: PostgreSQL PVC 10Gi, `local-path`. Resources are initial values: budgets come from evals (R13).
- Retention and the Temporal namespace: created by hand (below), not by ArgoCD.

## Register k3s-ci in ArgoCD **[verified 2026-12-08]**

ArgoCD runs on k3s-apps and manages k3s-ci as a second cluster. Use a declarative cluster Secret
(no `argocd` CLI login needed). Run once; the commands are safe to run again.

1. Check that k3s-apps reaches the k3s-ci API: a pod in k3s-apps runs
   `curl -sk https://<k3s-ci-api>:6443/version` → `401` (reachable, not authenticated).
2. On k3s-ci: create ServiceAccount `kube-system/argocd-manager`, bind it to `cluster-admin`
   (same as `argocd cluster add`), and create its token Secret `kube-system/argocd-manager-token`
   (type `kubernetes.io/service-account-token`).
3. On k3s-apps: create Secret `argocd/cluster-k3s-ci`, label
   `argocd.argoproj.io/secret-type=cluster`, with keys:
   - `name`: `k3s-ci` (the value for `DEST_CLUSTER_NAME`)
   - `server`: `https://<k3s-ci-api>:6443` (from the k3s-ci kubeconfig)
   - `config`: `{"bearerToken":"<token>","tlsClientConfig":{"insecure":false,"caData":"<CA from the k3s-ci kubeconfig>"}}`
   Create it with `kubectl create secret generic --dry-run=client -o yaml | kubectl apply -f -`.
   Never write the token to a file or to git.
4. Verify: `kubectl -n argocd exec argocd-application-controller-0 -- argocd admin cluster stats`
   lists the k3s-ci server. ArgoCD connects when the first Application targets it.

To remove: delete `argocd/cluster-k3s-ci` on k3s-apps, and the ServiceAccount, binding, and
token Secret on k3s-ci.

## Steps

1. Create the PostgreSQL Secret once in the target cluster. Passwords are random and never in git:

   ```bash
   KUBECONFIG=<k3s-ci-kubeconfig> deploy/environments/base/create-postgres-secret.sh
   ```

   Idempotent: an existing Secret is not changed. Later option: a secret manager (out of scope for the tracer bullet).
2. Set the repository values. `git remote -v` shows no remote yet: use the URL ArgoCD can read.

   ```bash
   export REPO_URL=git@github.com:Scrollout/temporal-agent-framework.git   # SSH: ArgoCD reads it with the deploy key
   export TARGET_REVISION=main        # branch, tag, or commit
   export DEST_CLUSTER_NAME=k3s-ci   # the NAME from `argocd cluster list`
   export KUBECONFIG=<k3s-apps-kubeconfig>
   deploy/environments/test/apply-application.sh
   ```

   If the repository is private: add repository credentials in ArgoCD first (`argocd repo add`).
3. Wait for sync, then create the Temporal namespace once:

   ```bash
   kubectl --context k3s-ci -n platform exec deploy/temporal-admintools -- \
     temporal operator namespace create -n default --retention 72h
   kubectl --context k3s-ci -n platform exec deploy/temporal-admintools -- temporal operator cluster health   # SERVING
   ```

Rollback: delete the Application (`kubectl -n argocd delete application network-test temporal-test postgres-test`). Data stays in the PVC.

## Status **[verified 2026-12-08]**

- Live deploy on k3s-ci: `postgres-test` and `temporal-test` are Synced and Healthy;
  `temporal operator cluster health` → SERVING; Temporal namespace `default` (72h); about 306 MiB.
- `TARGET_REVISION` is `001-tracer-bullet` until the branch is merged; then set it to `main`.

## Services **[verified 2026-12-10]** (T084)

ArgoCD deploys the services from the branch with the CI image digests (SC-007).

1. CI (push to `001-tracer-bullet` or `main`) builds each image once, pushes it to `ghcr.io/scrollout/<name>`
   (private), and publishes the artifact `image-digests`.
2. Promote: `tools/promote.sh test <ci-run-id>` writes the digests into the test overlays. Commit and push.
3. Applications (`argocd-services.yaml`, applied by `apply-application.sh`): `agents-test` (default
   ServiceAccounts with the pull Secret, test-only mock model), `credential-broker-test`, `control-api-test`,
   `agent-runtime-test`, `ui-test`. The migrations run as PreSync hooks.
4. One-time Secrets on k3s-ci (never in git):
   - `ghcr-pull` (type `docker-registry`) in `agents` and `agents-sandbox`: a classic PAT with only `read:packages`.
     `kubectl create secret docker-registry ghcr-pull --docker-server=ghcr.io --docker-username=<user> --docker-password=<pat>`.
   - `services/control-api/deploy/create-ingest-secret.sh --context k3s-ci --namespace agents`.
   - `services/credential-broker/deploy/create-credential-secret.sh --context k3s-ci --namespace agents --kind api_key --file <file>`
     (a random value: the broker upstream in test is the mock model).
5. Edges (`network/access.yaml`): UI `http://192.168.1.50:30881`, control-api `http://192.168.1.50:30880`.
   The UI calls the control-api edge; control-api allows the UI origin (CORS).
6. Budget gate: after each promotion, `.github/workflows/evals-test.yml` waits until k3s-ci runs the overlay
   digests, measures, and checks against `tools/evals/results/test-baseline.json`. A regression fails the workflow.
   It runs on a self-hosted runner (labels `self-hosted`, `k3s-ci`). One-time setup: `tools/evals/README.md`,
   "CI gate on test".

Reference result (2026-12-10, T189): images of CI run `48578016966` (commit `1b3c9d5`), overlays at commit `1fabedf`,
stack checked at commit `5de7bfb`. All Applications Synced and Healthy. The digests equal the dev record
(`deploy/environments/dev/README.md`, "Reference result, CI images (T189, SC-007)").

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
| Pod `imageID` (5 Deployments, 2 migrate Jobs) | Each equals the ghcr digest above; runner image in the agent-runtime ConfigMap equals `agent-runner` |
| `us1_start_stream.sh --context k3s-ci` | 40 passed, 0 failed (1 min 59 s); `/internal/v1` through edge `30880` answers 404 (T190) |
| `us2_stop.sh` | 38 passed, 0 failed (35 s) |
| `us3_cli.sh` | 92 passed, 0 failed (44 s) |
| `us4_durability.sh` | 107 passed, 0 failed (4 min 24 s); retry after `kill` 33.9 s, `delete` 5.6 s, `rollout` 5.4 s |
| `telemetry_check.sh` | 8 passed, 0 failed (1 min 27 s) |
| Playwright, UI edge (`E2E_UI_URL=http://192.168.1.50:30881`) | 7 passed, 0 failed (2.7 min) |
| `evals-test` gate, run `48588893018` (`tools/evals/results/test-latest.json`) | Passed: idle 18.7 / 8.5 / 4.7 MiB, time to first output p90 5.8 s, stop p90 26 ms, 305 MiB per run (node delta only) |

- The port-forward check gave `0` after each step (only `k3s-ci` port-forwards of the e2e scripts counted).
- Playwright env: as in the earlier record below.
- The gate ran after the e2e scripts (no other load on k3s-ci). It was started by hand (`workflow_dispatch`):
  the push gate of `1fabedf` (run `48583054558`) failed on the defect below, and `5de7bfb` changed no test overlay.
- The sandbox pod is gone about 2.2 s after a stop (T192 SIGTERM handler); it was about 11.5 s before.
- Defect found on test and fixed (`5de7bfb`): the API server patch of `network/kustomization.yaml` named egress
  rule 2, but T188 and T190 added a rule to the base. Kustomize failed, so `network-test` did not sync
  (ComparisonError), agent-runtime could not reach the 8081 ports, and runs gave no output.
  `task network-api-address` now renders the test and prod network overlays in CI.

Earlier reference result (2026-12-10, T084): images of CI run `48531431979`, overlays at commit `64bef52`.
US1 37, US2 38, US3 92, US4 107, telemetry 8, Playwright 7 passed, 0 failed; evals within the budgets
(idle 14.8 / 9.3 / 4.4 MiB, time to first output p90 6.2 s, stop p90 171 ms, 304 MiB per run).

- Playwright env: `E2E_MOCK_MODEL_URL` = a port-forward to `svc/mock-model`,
  `E2E_CLI="<cli> --api-url http://192.168.1.50:30880"`,
  `E2E_RESTART_CMD="kubectl --context k3s-ci -n agents delete pod -l app.kubernetes.io/name=agent-runtime"`.
- Defects found on test and fixed: control-api had no info-level run logs (`5a2a31a`); the UI called its own
  origin for `/v1` (`9c61d92`); the UI failed every call outside a secure context (`82b3916`).

## Open items

- prod deploy on k3s-apps: `tools/promote.sh prod` (digests from test, after a passed `evals-test` gate), then the steps in `deploy/environments/prod/README.md` "Services".
- prod UI: keep `apiBaseUrl: ""` in `apps/ui/deploy/overlays/prod`. Traefik serves the UI and `/v1` on one origin
  (`deploy/environments/prod/network/access.yaml`), so prod needs no CORS. test differs: k3s-ci has no Traefik.
  After the prod deploy: start a run from the UI and check that the answer streams.

## Repository access for ArgoCD **[verified 2026-12-08]**

ArgoCD reads the private repository over SSH with a read-only deploy key.

- GitHub: deploy key `argocd-k3s-apps (read-only)` on the repository.
- k3s-apps: Secret `argocd/repo-temporal-agent-framework`, label
  `argocd.argoproj.io/secret-type=repository`, keys `type=git`, `url=<ssh-url>`, `sshPrivateKey`.
- The private key exists only in that Secret. To rotate: create a new key pair, add the public key
  as a read-only deploy key, replace the Secret, then delete the old deploy key.
