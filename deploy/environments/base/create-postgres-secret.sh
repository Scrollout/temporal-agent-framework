#!/usr/bin/env bash
# Create or complete Secret `postgres-credentials` in the platform namespace, once per cluster.
# Idempotent: existing keys are never changed (no silent rotation). Missing keys are added.
# Passwords are random and stay only in the cluster. Never in git. This script never prints them.
# Also copies the two service logins into per-service Secrets in the agents namespace (Jobs and
# Pods there cannot read the platform namespace):
#   <svc>-db-migrate  key `password`  login <db>      (migration Job only)
#   <svc>-db-app      key `password`  login <db>_app  (the service only)
# Usage: KUBECONFIG=<file> [KUBE_CONTEXT=<ctx>] [PLATFORM_NAMESPACE=platform] [AGENTS_NAMESPACE=agents] create-postgres-secret.sh
set -euo pipefail
: "${KUBECONFIG:?Set KUBECONFIG}"
NS="${PLATFORM_NAMESPACE:-platform}"
AGENTS_NS="${AGENTS_NAMESPACE:-agents}"
K=(kubectl ${KUBE_CONTEXT:+--context "$KUBE_CONTEXT"})
KEYS=(postgres temporal temporal_visibility control_api credential_broker control_api_app credential_broker_app)
gen() { openssl rand -hex 24; }

"${K[@]}" get ns "$NS" >/dev/null 2>&1 || "${K[@]}" create ns "$NS"
if ! "${K[@]}" -n "$NS" get secret postgres-credentials >/dev/null 2>&1; then
  args=()
  for k in "${KEYS[@]}"; do args+=("--from-literal=$k=$(gen)"); done
  "${K[@]}" -n "$NS" create secret generic postgres-credentials "${args[@]}"
else
  # Add missing keys only. The patch goes in through stdin, not argv.
  added=()
  for k in "${KEYS[@]}"; do
    if [ -z "$("${K[@]}" -n "$NS" get secret postgres-credentials -o "jsonpath={.data.$k}")" ]; then
      printf '{"stringData":{"%s":"%s"}}' "$k" "$(gen)" \
        | "${K[@]}" -n "$NS" patch secret postgres-credentials --type merge --patch-file /dev/stdin >/dev/null
      added+=("$k")
    fi
  done
  if [ "${#added[@]}" -eq 0 ]; then
    echo "Secret postgres-credentials exists in $NS: unchanged."
  else
    echo "Secret postgres-credentials in $NS: added keys: ${added[*]}"
  fi
fi

# Per-service copies in the agents namespace (derived data: always re-synced from the source).
"${K[@]}" get ns "$AGENTS_NS" >/dev/null 2>&1 || "${K[@]}" create ns "$AGENTS_NS"
copy() { # <target secret> <source key>
  "${K[@]}" -n "$NS" get secret postgres-credentials -o "jsonpath={.data.$2}" | base64 -d \
    | "${K[@]}" -n "$AGENTS_NS" create secret generic "$1" --from-file=password=/dev/stdin \
        --dry-run=client -o yaml \
    | "${K[@]}" -n "$AGENTS_NS" apply -f - >/dev/null
  echo "Secret $1 synced in $AGENTS_NS."
}
copy control-api-db-migrate        control_api
copy control-api-db-app            control_api_app
copy credential-broker-db-migrate  credential_broker
copy credential-broker-db-app      credential_broker_app
