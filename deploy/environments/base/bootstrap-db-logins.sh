#!/usr/bin/env bash
# One-time bootstrap of the two-login setup (research R10 "Logins") on an EXISTING PostgreSQL.
# The init script runs only on an empty data directory; this runs the same file
# (20-service-logins.sh from ConfigMap postgres-init) inside postgres-0 as superuser `postgres`.
# Idempotent: safe to run again (a re-run resets the `<db>_app` passwords to the Secret values).
# Passwords stay inside the pod (env from Secret postgres-credentials); nothing is printed.
# Order: 1. create-postgres-secret.sh  2. apply the platform (pod restarts with the new env)
#        3. this script.
# Usage: bootstrap-db-logins.sh --context <kube-context> --namespace <platform-namespace>
set -euo pipefail
ctx="" ns=""
while [ $# -gt 0 ]; do
  case "$1" in
    --context)   ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$ctx" ] && [ -n "$ns" ] || { echo "Usage: $0 --context <ctx> --namespace <ns>" >&2; exit 2; }
K=(kubectl --context "$ctx" -n "$ns")
"${K[@]}" wait --for=condition=Ready pod/postgres-0 --timeout=120s
"${K[@]}" exec postgres-0 -c postgres -- bash /docker-entrypoint-initdb.d/20-service-logins.sh
echo "Service logins ready in $ctx/$ns."
