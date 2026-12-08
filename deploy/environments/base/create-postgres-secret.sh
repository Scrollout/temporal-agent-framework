#!/usr/bin/env bash
# Create Secret `postgres-credentials` in the platform namespace, once per cluster. Idempotent:
# an existing Secret is never changed. Passwords are random and stay only in the cluster. Never in git.
# Usage: KUBECONFIG=<file> [KUBE_CONTEXT=<ctx>] [PLATFORM_NAMESPACE=platform] create-postgres-secret.sh
set -euo pipefail
: "${KUBECONFIG:?Set KUBECONFIG}"
NS="${PLATFORM_NAMESPACE:-platform}"
K=(kubectl ${KUBE_CONTEXT:+--context "$KUBE_CONTEXT"})
"${K[@]}" get ns "$NS" >/dev/null 2>&1 || "${K[@]}" create ns "$NS"
if "${K[@]}" -n "$NS" get secret postgres-credentials >/dev/null 2>&1; then
  echo "Secret postgres-credentials exists in $NS: unchanged."
  exit 0
fi
gen() { openssl rand -hex 24; }
"${K[@]}" -n "$NS" create secret generic postgres-credentials \
  --from-literal=postgres="$(gen)" \
  --from-literal=temporal="$(gen)" \
  --from-literal=temporal_visibility="$(gen)" \
  --from-literal=control_api="$(gen)" \
  --from-literal=credential_broker="$(gen)"
