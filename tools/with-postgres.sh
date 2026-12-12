#!/usr/bin/env bash
# Runs a command with a PostgreSQL superuser URL in the environment variable named by the first argument.
# If that variable is already set: runs the command unchanged (e.g. a shared local server).
# Otherwise: starts a throwaway container with the pinned PostgreSQL version, runs the command, then removes the container.
# The version comes from deploy/environments/base/kustomization.yaml, the single pin (ADR-0011).
# Usage: tools/with-postgres.sh <ENV_VAR> <command> [args...]
set -euo pipefail

usage="usage: with-postgres.sh <ENV_VAR> <command> [args...]"
var="${1:?$usage}"
shift
if [ $# -eq 0 ]; then
  echo "$usage" >&2
  exit 2
fi
if [ -n "${!var:-}" ]; then
  exec "$@"
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
pin_file="$root/deploy/environments/base/kustomization.yaml"
tag=$(awk '/- name: postgres$/{f=1;next} f&&/newTag:/{gsub(/"/,"",$2);print $2;exit}' "$pin_file")
if [ -z "$tag" ]; then
  echo "with-postgres: no PostgreSQL pin found in $pin_file" >&2
  exit 1
fi

pw="$(openssl rand -hex 16)"
if [ "${GITHUB_ACTIONS:-}" = "true" ]; then
  echo "::add-mask::$pw"
fi
name="pg-test-$(openssl rand -hex 6)"
docker run -d --rm --name "$name" -e POSTGRES_PASSWORD="$pw" -p 127.0.0.1::5432 "postgres:$tag" >/dev/null
trap 'docker rm -f -v "$name" >/dev/null 2>&1 || true' EXIT
port=$(docker port "$name" 5432/tcp | head -n1 | awk -F: '{print $NF}')
# The image's init server listens only on the Unix socket, so a TCP check waits for the final server.
until docker exec "$name" pg_isready -U postgres -h 127.0.0.1 -q; do sleep 1; done
echo "with-postgres: postgres:$tag on 127.0.0.1:$port ($var)" >&2
export "$var=postgres://postgres:$pw@127.0.0.1:$port/postgres"
"$@"
