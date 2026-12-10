# test platform: PostgreSQL 16.6 + Temporal 1.32.3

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

## Open items

- prod deploy on k3s-apps (same steps with `prod/`).
- Services on k3s-ci (T084, deferred 2026-12-10). Missing pieces, in order:
  1. Images: CI has never published one. The `image` job of `.github/workflows/ci.yml` runs only on a push to `main`.
     The repository variables `IMAGE_REGISTRY` and `IMAGE_NAMESPACE` are not set.
  2. Pins: the test overlays (`services/*/deploy/overlays/test`, `apps/ui/deploy/overlays/test`) pin `registry.invalid` placeholders.
     Replace them with the CI digests, including `AGENT_RUNTIME_SANDBOX_IMAGE` (SC-007: same digests in prod later).
  3. Pull access: if the registry is private, create a pull Secret in `agents` and `agents-sandbox` on k3s-ci.
  4. ArgoCD: no Application exists for the services, `ui`, or `tools/e2e/mock-model/deploy` (test only, never prod).
  5. Secrets on k3s-ci: `services/control-api/deploy/create-ingest-secret.sh` and
     `services/credential-broker/deploy/create-credential-secret.sh`. For the e2e scenarios, the broker upstream is the mock model.
  6. Git: ArgoCD reads branch `001-tracer-bullet` from GitHub. Push it before the sync.
  7. Run `tools/e2e/*.sh --context k3s-ci` and `tools/e2e/telemetry_check.sh --context k3s-ci`.
     Then run `task evals:measure -- --context k3s-ci --environment test`.

## Repository access for ArgoCD **[verified 2026-12-08]**

ArgoCD reads the private repository over SSH with a read-only deploy key.

- GitHub: deploy key `argocd-k3s-apps (read-only)` on the repository.
- k3s-apps: Secret `argocd/repo-temporal-agent-framework`, label
  `argocd.argoproj.io/secret-type=repository`, keys `type=git`, `url=<ssh-url>`, `sshPrivateKey`.
- The private key exists only in that Secret. To rotate: create a new key pair, add the public key
  as a read-only deploy key, replace the Secret, then delete the old deploy key.
