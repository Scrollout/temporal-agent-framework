#!/usr/bin/env bash
# Remove the dev platform. DELETE_DATA=1 also deletes the PostgreSQL volume, the Secret and the namespace.
set -euo pipefail
cd "$(dirname "$0")"
: "${KUBECONFIG:?Set KUBECONFIG to the dev cluster kubeconfig}"
# shellcheck disable=SC1091
. ./versions.env
NS="$PLATFORM_NAMESPACE"
helm uninstall temporal -n "$NS" 2>/dev/null || true
kubectl -n "$NS" delete statefulset/postgres service/postgres configmap/postgres-init --ignore-not-found
if [ "${DELETE_DATA:-0}" = 1 ]; then
  kubectl delete ns "$NS" --ignore-not-found
fi
