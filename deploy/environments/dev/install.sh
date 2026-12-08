#!/usr/bin/env bash
# Install the dev platform (PostgreSQL + Temporal) into the cluster in $KUBECONFIG.
# Idempotent: run again to upgrade. Versions: versions.env. Passwords: generated once, stored only in the cluster.
set -euo pipefail
cd "$(dirname "$0")"
: "${KUBECONFIG:?Set KUBECONFIG to the dev cluster kubeconfig}"
# shellcheck disable=SC1091
. ./versions.env
NS="$PLATFORM_NAMESPACE"

kubectl get ns "$NS" >/dev/null 2>&1 || kubectl create ns "$NS"

if ! kubectl -n "$NS" get secret postgres-credentials >/dev/null 2>&1; then
  gen() { openssl rand -hex 24; }
  kubectl -n "$NS" create secret generic postgres-credentials \
    --from-literal=postgres="$(gen)" \
    --from-literal=temporal="$(gen)" \
    --from-literal=temporal_visibility="$(gen)" \
    --from-literal=control_api="$(gen)" \
    --from-literal=credential_broker="$(gen)"
fi

sed "s#__POSTGRES_IMAGE__#${POSTGRES_IMAGE}#" postgres.yaml | kubectl -n "$NS" apply -f -
kubectl -n "$NS" rollout status statefulset/postgres --timeout=180s

helm repo add temporal "$TEMPORAL_CHART_REPO" --force-update >/dev/null
helm upgrade --install temporal temporal/temporal --version "$TEMPORAL_CHART_VERSION" \
  --namespace "$NS" -f temporal-values.yaml --wait --timeout 10m

kubectl -n "$NS" exec deploy/temporal-admintools -- \
  temporal operator namespace describe -n "$TEMPORAL_NAMESPACE" >/dev/null 2>&1 \
  || kubectl -n "$NS" exec deploy/temporal-admintools -- \
    temporal operator namespace create -n "$TEMPORAL_NAMESPACE" --retention "$TEMPORAL_RETENTION"
echo "Platform ready in namespace $NS."
