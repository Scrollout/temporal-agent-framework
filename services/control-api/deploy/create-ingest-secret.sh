#!/usr/bin/env bash
# Create Secret control-api-ingest (key: token): the service credential of the ingest API.
# control-api checks it; agent-runtime sends it (both mount the Secret; same namespace).
# Run once per environment. The value is random, never printed, and never stored in git.
# Usage: create-ingest-secret.sh --context <ctx> --namespace <ns> [--rotate]
# Idempotent: an existing Secret stays unchanged. --rotate writes a new value; then restart both
# Deployments (control-api and agent-runtime read the file at start).
set -euo pipefail

usage() { sed -n '2,7p' "$0" >&2; exit 2; }

ctx="" ns="" rotate=0
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:-}"; shift 2 ;;
    --namespace) ns="${2:-}"; shift 2 ;;
    --rotate) rotate=1; shift ;;
    *) echo "Unknown argument: $1" >&2; usage ;;
  esac
done
[ -n "$ctx" ] || { echo "--context is required" >&2; usage; }
[ -n "$ns" ] || { echo "--namespace is required" >&2; usage; }

K=(kubectl --context "$ctx" -n "$ns")
if [ "$rotate" -eq 0 ] && "${K[@]}" get secret control-api-ingest >/dev/null 2>&1; then
  echo "Secret control-api-ingest exists in namespace $ns: unchanged."
  exit 0
fi

# The value goes through a pipe only: never in argv, never on the terminal.
openssl rand -hex 32 | tr -d '\n' \
  | "${K[@]}" create secret generic control-api-ingest --from-file=token=/dev/stdin \
      --dry-run=client -o yaml \
  | "${K[@]}" apply -f - >/dev/null
if [ "$rotate" -eq 1 ]; then
  echo "Secret control-api-ingest rotated in namespace $ns. Restart: kubectl -n $ns rollout restart deploy/control-api deploy/agent-runtime"
else
  echo "Secret control-api-ingest created in namespace $ns (context $ctx)."
fi
