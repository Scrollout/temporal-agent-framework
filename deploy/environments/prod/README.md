# prod platform: PostgreSQL 16.6 + Temporal 1.32.3

Target: prod (cluster `k3s-apps`, same cluster as ArgoCD). **[unverified]**: written and checked offline only. The clusters were stopped when this was written;
nothing was applied there.

## Files

- `kustomization.yaml`: PostgreSQL = `../base` + patches (storage, resources).
- `temporal-values.yaml`: Temporal Helm values on top of `../base/temporal-values.yaml`.
- `argocd-application.yaml`: ArgoCD Applications `postgres-prod` (Kustomize path) and `temporal-prod` (Helm chart 1.9.0 + values ref, sync retry). Two Applications: ArgoCD runs the chart's schema hook before all other resources of the same Application.
- `argocd-application.yaml` also holds `otel-collector-prod` (OpenTelemetry Collector chart 0.184.3, values `../base/otel-collector-values.yaml`; R15: OTLP/HTTP 4318, `debug` exporter, no backend). Read spans: `kubectl -n platform logs deploy/otel-collector`.
- `network/`: NetworkPolicies for `agents` and `agents-sandbox` (base: `../base/network`). Patches the Kubernetes API server address for agent-runtime egress.
  Change it: edit the `value` in `network/kustomization.yaml` (check: `kubectl get endpoints kubernetes -n default`). `kubectl port-forward` bypasses NetworkPolicy.
- `apply-application.sh`: fills the placeholders and applies the Applications. Application `network-prod` applies `network/` with the platform.

Pins: PostgreSQL in `../base/kustomization.yaml`; chart version in `argocd-application.yaml` and `../dev/versions.env`.
Check: `../base/check-pins.sh`.

## Choices

- `numHistoryShards: 128`. Fixed after first install. Room to run more history pods later without a data
  migration; small cost on one pod. Same value in test and prod: test shows prod behaviour. Dev uses 4.
- Storage: PostgreSQL PVC 20Gi, `local-path`. Resources are initial values: budgets come from evals (R13).
- Retention and the Temporal namespace: created by hand (below), not by ArgoCD.

## Steps

1. Create the PostgreSQL Secret once in the target cluster. Passwords are random and never in git:

   ```bash
   KUBECONFIG=<k3s-apps-kubeconfig> deploy/environments/base/create-postgres-secret.sh
   ```

   Idempotent: an existing Secret is not changed. Later option: a secret manager (out of scope for the tracer bullet).
2. Set the repository values. `git remote -v` shows no remote yet: use the URL ArgoCD can read.

   ```bash
   export REPO_URL=git@github.com:Scrollout/temporal-agent-framework.git   # SSH: ArgoCD reads it with the deploy key
   export TARGET_REVISION=main        # branch, tag, or commit
   # destination is https://kubernetes.default.svc (no variable)
   export KUBECONFIG=<k3s-apps-kubeconfig>
   deploy/environments/prod/apply-application.sh
   ```

   If the repository is private: add repository credentials in ArgoCD first (`argocd repo add`).
3. Wait for sync, then create the Temporal namespace once:

   ```bash
   kubectl --context k3s-apps -n platform exec deploy/temporal-admintools -- \
     temporal operator namespace create -n default --retention 168h
   kubectl --context k3s-apps -n platform exec deploy/temporal-admintools -- temporal operator cluster health   # SERVING
   ```

Rollback: delete the Application (`kubectl -n argocd delete application network-prod temporal-prod postgres-prod`). Data stays in the PVC.

## Open items

- Live deploy not done (clusters stopped).
- Repository URL and `TARGET_REVISION`.
- Run-time validation of the Application (multi-source + `ServerSideApply`) on the real ArgoCD version.

## Status **[verified 2026-12-08]**

- Live deploy on k3s-apps: `postgres-prod` and `temporal-prod` are Synced and Healthy;
  `temporal operator cluster health` → SERVING; Temporal namespace `default` (168h).
- `TARGET_REVISION` is `001-tracer-bullet` until the branch is merged; then set it to `main`.
- Node kernel: boot 7.0.0-38-generic; kernel packages on hold. Kernel 7.0.0-42 broke signals inside
  containers (AppArmor). See ADR-0012.

## Traefik client address **[verified 2026-12-08]**

Apply once: `kubectl --context k3s-apps apply -f deploy/environments/prod/cluster/traefik-config.yaml`.
It sets `externalTrafficPolicy: Local` on the k3s Traefik Service, so the `lan-only` allowlist sees
the client address. Check with a stand-in `ui`: LAN host → 200; a source outside 192.168.1.0/24
(e.g. a pod) → 403.
