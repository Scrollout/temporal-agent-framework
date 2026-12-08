#!/usr/bin/env bash
# Create or update Secret credential-broker-credential (key: credential) from a file.
# Run by a human, once per environment. The value is never printed and never stored in git.
# Usage: create-credential-secret.sh --context <ctx> --namespace <ns> --kind api_key|subscription_token --file <path> [--allow-subscription-token]
# api_key: test and prod. subscription_token: dev only; needs --allow-subscription-token.
set -euo pipefail

usage() { sed -n '2,6p' "$0" >&2; exit 2; }

ctx="" ns="" kind="" file="" allow_sub=0
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:-}"; shift 2 ;;
    --namespace) ns="${2:-}"; shift 2 ;;
    --kind) kind="${2:-}"; shift 2 ;;
    --file) file="${2:-}"; shift 2 ;;
    --allow-subscription-token) allow_sub=1; shift ;;
    *) echo "Unknown argument: $1" >&2; usage ;;
  esac
done

[ -n "$ctx" ] || { echo "--context is required" >&2; usage; }
[ -n "$ns" ] || { echo "--namespace is required" >&2; usage; }
[ -n "$file" ] || { echo "--file is required" >&2; usage; }
case "$kind" in
  api_key) ;;
  subscription_token)
    [ "$allow_sub" -eq 1 ] || { echo "Refused: subscription_token is for dev only. Pass --allow-subscription-token." >&2; exit 1; } ;;
  *) echo "--kind must be api_key or subscription_token" >&2; usage ;;
esac
[ -f "$file" ] && [ -r "$file" ] || { echo "Cannot read file: $file" >&2; exit 1; }
[ -s "$file" ] || { echo "File is empty: $file" >&2; exit 1; }

# --dry-run=client -o yaml renders the Secret to the pipe only; the value is never echoed to the terminal.
kubectl --context "$ctx" -n "$ns" create secret generic credential-broker-credential \
  --from-file=credential="$file" --dry-run=client -o yaml \
  | kubectl --context "$ctx" -n "$ns" apply -f - >/dev/null
echo "Secret credential-broker-credential applied in namespace $ns (context $ctx, kind $kind)."
