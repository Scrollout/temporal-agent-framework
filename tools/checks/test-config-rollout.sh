#!/usr/bin/env bash
# Test the config-rollout check: each testdata/config-rollout/bad/* must fail, each good/* must pass.
# Usage: tools/checks/test-config-rollout.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
data="$here/testdata/config-rollout"
fail=0
for d in "$data"/good/*/; do
  if ! "$here/config-rollout.py" "$d" >/dev/null; then
    echo "FAIL: expected pass: $d"; fail=1
  fi
done
for d in "$data"/bad/*/; do
  rc=0; "$here/config-rollout.py" "$d" >/dev/null || rc=$?
  if [ "$rc" -ne 1 ]; then
    echo "FAIL: expected exit 1, got $rc: $d"; fail=1
  fi
done
[ "$fail" -eq 0 ] && echo "test-config-rollout: ok"
exit "$fail"
