#!/usr/bin/env bash
# Lint PostgreSQL migrations with Squawk (.squawk.toml). Checks each migration that is not in
# tools/checks/squawk-baseline.txt: a new migration must pass all rules.
set -euo pipefail
cd "$(dirname "$0")/../.."
baseline=tools/checks/squawk-baseline.txt
mapfile -t files < <(printf '%s\n' services/*/migrations/*.sql | grep -vxF -f <(grep -v '^#' "$baseline") || true)
if [ "${#files[@]}" -eq 0 ]; then
  echo "squawk: no migrations after the baseline"
  exit 0
fi
squawk "${files[@]}"
