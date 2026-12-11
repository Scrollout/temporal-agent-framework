# prod platform: PostgreSQL 16.6 + Temporal 1.32.3

> **Undeployed on 2026-12-10.** The owner decided to run dev on k3s-apps (`../dev/README.md`), in the namespaces prod used.
> ArgoCD Applications `network-prod`, `postgres-prod`, `temporal-prod` deleted with cascade; namespaces `agents`, `agents-sandbox`, `platform` deleted on k3s-apps, PVC data included.
> Kept: the files here, the prod overlays, `tools/promote.sh prod`, `cluster/traefik-config.yaml` (applied to kube-system, unchanged).
>
> Redeploy: dev and prod use the same namespaces on k3s-apps. First move or undeploy dev
> (delete its nine `*-dev` Applications with cascade, then the namespaces). Then run Steps 1 to 3 and "Services" below.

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
- `argocd-services.yaml`: Applications for the services (T179): `agents-prod` (`agents/`: default ServiceAccounts with the pull Secret; no mock model), `credential-broker-prod`, `control-api-prod`, `agent-runtime-prod`, `ui-prod`. `apply-application.sh` applies it after `argocd-application.yaml`.
- `agents/`: default ServiceAccounts of `agents` and `agents-sandbox` with the pull Secret `ghcr-pull`.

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

- Services on prod: the steps in "Services" are written and tested offline only. Not deployed yet.
- Repository URL and `TARGET_REVISION`.
- Run-time validation of the Application (multi-source + `ServerSideApply`) on the real ArgoCD version.

## Status **[verified 2026-12-08]**

- Live deploy on k3s-apps: `postgres-prod` and `temporal-prod` are Synced and Healthy;
  `temporal operator cluster health` → SERVING; Temporal namespace `default` (168h).
- `TARGET_REVISION` is `main`.
- Node kernel: boot 7.0.0-38-generic; kernel packages on hold. Kernel 7.0.0-42 broke signals inside
  containers (AppArmor). See ADR-0012.

## Traefik client address **[verified 2026-12-08]**

Apply once: `kubectl --context k3s-apps apply -f deploy/environments/prod/cluster/traefik-config.yaml`.
It sets `externalTrafficPolicy: Local` on the k3s Traefik Service, so the `lan-only` allowlist sees
the client address. Check with a stand-in `ui`: LAN host → 200; a source outside 192.168.1.0/24
(e.g. a pod) → 403.

## Services **[unverified]** (T179)

Prod runs only the digests that passed the budget gate on test (Constitution: "Prod MUST run only
artifacts that passed test"; SC-007: same digests in every environment).
Written and tested offline (`task promote`). Nothing was applied to prod.

1. Promote to test: `tools/promote.sh test <ci-run-id>`, commit, push (`../test/README.md`, "Services").
2. Wait until the job `evals-gate-test` of `.github/workflows/evals-test.yml` passes for that push.
   It measures the test digests on k3s-ci and checks them against `tools/evals/results/test-baseline.json`.
3. Run `git fetch`. The gate commit must exist locally.
4. Run `tools/promote.sh prod`. It takes no CI run: it reads the digests from the test overlays.
   - It refuses if no `evals-gate-test` job passed on a commit whose test overlays pin the same digests.
   - It refuses a placeholder digest in a test overlay.
   - Then it refuses if no `verify-weekly` job of `.github/workflows/verify-weekly.yml` passed on `main`,
     on the gate commit or an ancestor of it, and ended at most 7 days (UTC) before the script runs (spec 002 FR-023).
     No bypass: run `gh workflow run verify-weekly.yml --ref main`, wait for it to pass (≤ 2 h), `git fetch`, then run it again.
   - It writes control-api, agent-runtime, credential-broker, ui, and the runner image. Never the mock model.
   - It prints the gate run, the weekly run, and their commits. Put them in the commit message: the commit is the record.
5. Commit the prod overlays and push to the branch that the prod Applications track (`TARGET_REVISION`).
6. One-time Secrets on k3s-apps (never in git):
   - `ghcr-pull` (type `docker-registry`) in `agents` and `agents-sandbox`: a classic PAT with only `read:packages`.
   - `services/control-api/deploy/create-ingest-secret.sh --context k3s-apps --namespace agents`.
   - `services/credential-broker/deploy/create-credential-secret.sh --context k3s-apps --namespace agents --kind api_key --file <file>`.
     Use the prod Anthropic API key: one key per environment. A subscription token is refused.
7. Apply the Applications once: `deploy/environments/prod/apply-application.sh` (Steps, item 2).
   Later promotions need steps 1 to 5 and step 9: ArgoCD syncs the pushed overlays.
8. Check: all Applications Synced and Healthy. From a LAN host: start a run in the UI and check that the answer streams.
   Never run the e2e scripts or the evals against prod: they use the test-only mock model.
9. After each promotion and sync: run the light post-promotion probe (spec 002 FR-022, FR-022b):
   `task verify:probe -- --context k3s-apps --environment prod`.
   - It reads `GET /internal/v1/invariants` and `GET /internal/v1/health` of control-api and credential-broker.
     It is read-only: no run, no history export, no model check. It finishes in under 1 minute (SC-008).
   - It refuses to read a Service that belongs to another environment (exit 3). dev and prod share the namespaces on k3s-apps.
   - Exit 0: each count is 0 and each dependency is `ok`.
   - Exit 1: a count is above 0, or a dependency is not `ok`. Open an issue with the output: property ids and counts only.
     Then decide about a rollback to the previous digests (below). Nothing rolls back by itself.
   - Exit 3: an endpoint cannot be reached, or prod is not deployed. Fix the access, then run it again.
   - Never run `task verify:runtime` against prod: it refuses prod (exit 3).

Rollback: run `git revert` on the promotion commit, then push. ArgoCD syncs the previous digests.
After the sync: run step 9 again.
