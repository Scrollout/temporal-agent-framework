#!/usr/bin/env bash
# Install the dev platform (PostgreSQL + Temporal + OpenTelemetry Collector) into the cluster in $KUBECONFIG.
# Shared parts live in ../base. Idempotent: run again to upgrade. Versions: versions.env. Passwords: generated once, stored only in the cluster.
set -euo pipefail
cd "$(dirname "$0")"
: "${KUBECONFIG:?Set KUBECONFIG to the dev cluster kubeconfig}"
# shellcheck disable=SC1091
. ./versions.env
NS="$PLATFORM_NAMESPACE"; export PLATFORM_NAMESPACE

../base/create-postgres-secret.sh
kubectl -n "$NS" apply -k .
kubectl -n "$NS" rollout status statefulset/postgres --timeout=180s

helm repo add temporal "$TEMPORAL_CHART_REPO" --force-update >/dev/null
helm upgrade --install temporal temporal/temporal --version "$TEMPORAL_CHART_VERSION" \
  --namespace "$NS" -f ../base/temporal-values.yaml -f temporal-values.yaml --wait --timeout 10m

kubectl -n "$NS" exec deploy/temporal-admintools -- \
  temporal operator namespace describe -n "$TEMPORAL_NAMESPACE" >/dev/null 2>&1 \
  || kubectl -n "$NS" exec deploy/temporal-admintools -- \
    temporal operator namespace create -n "$TEMPORAL_NAMESPACE" --retention "$TEMPORAL_RETENTION"
helm repo add open-telemetry "$OTEL_COLLECTOR_CHART_REPO" --force-update >/dev/null
helm upgrade --install otel-collector open-telemetry/opentelemetry-collector --version "$OTEL_COLLECTOR_CHART_VERSION" \
  --namespace "$NS" -f ../base/otel-collector-values.yaml --wait --timeout 5m

# Network policies (agents, agents-sandbox). The API server address is the live node address.
API_IP=$(kubectl -n default get endpoints kubernetes -o jsonpath='{.subsets[0].addresses[0].ip}')
[ -n "$API_IP" ] || { echo "Cannot read the Kubernetes API server address" >&2; exit 1; }
kubectl kustomize network | sed "s#192.0.2.10/32#${API_IP}/32#" | kubectl apply -f -

echo "Platform ready in namespace $NS."
