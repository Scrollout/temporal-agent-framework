# test platform: PostgreSQL 16.6 + Temporal 1.32.3

Target: test (cluster `k3s-ci`). **[unverified]**: written and checked offline only. The clusters were stopped when this was written;
nothing was applied there.

## Files

- `kustomization.yaml`: PostgreSQL = `../base` + patches (storage, resources).
- `temporal-values.yaml`: Temporal Helm values on top of `../base/temporal-values.yaml`.
- `argocd-application.yaml`: ArgoCD Application `platform-test` (3 sources: Kustomize path, Helm chart 1.9.0, values ref).
- `apply-application.sh`: fills the placeholders and applies the Application.

Pins: PostgreSQL in `../base/kustomization.yaml`; chart version in `argocd-application.yaml` and `../dev/versions.env`.
Check: `../base/check-pins.sh`.

## Choices

- `numHistoryShards: 128`. Fixed after first install. Room to run more history pods later without a data
  migration; small cost on one pod. Same value in test and prod: test shows prod behaviour. Dev uses 4.
- Storage: PostgreSQL PVC 10Gi, `local-path`. Resources are initial values: budgets come from evals (R13).
- Retention and the Temporal namespace: created by hand (below), not by ArgoCD.

## Register k3s-ci in ArgoCD **[unverified]**

ArgoCD runs on k3s-apps and must manage k3s-ci as a second cluster. Not done yet. Steps:

```bash
# kubeconfig/context names k3s-apps and k3s-ci are from the owner setup
argocd login <argocd-host> --grpc-web
argocd cluster add k3s-ci --name k3s-ci --kubeconfig <file-with-k3s-ci-context>
argocd cluster list     # k3s-ci is listed; NAME is the value for DEST_CLUSTER_NAME
```

The k3s-ci API server address MUST be reachable from k3s-apps (check the Hyper-V network). If it is not: fix the network first.

## Steps

1. Create the PostgreSQL Secret once in the target cluster. Passwords are random and never in git:

   ```bash
   KUBECONFIG=<k3s-ci-kubeconfig> deploy/environments/base/create-postgres-secret.sh
   ```

   Idempotent: an existing Secret is not changed. Later option: a secret manager (out of scope for the tracer bullet).
2. Set the repository values. `git remote -v` shows no remote yet: use the URL ArgoCD can read.

   ```bash
   export REPO_URL=<git-url>          # placeholder: no remote is configured yet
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

Rollback: delete the Application (`kubectl -n argocd delete application platform-test`). Data stays in the PVC.

## Open items

- Live deploy not done (clusters stopped).
- k3s-ci registration in ArgoCD (above) not done.
- Repository URL and `TARGET_REVISION`.
- Run-time validation of the Application (multi-source + `ServerSideApply`) on the real ArgoCD version.
