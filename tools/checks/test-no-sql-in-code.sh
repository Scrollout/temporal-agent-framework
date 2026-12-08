#!/usr/bin/env bash
# Test the no-sql-in-code check: bad/*.rs must fail, good/*.rs must pass.
# Usage: tools/checks/test-no-sql-in-code.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
check="$here/no-sql-in-code.sh"
data="$here/testdata/no-sql-in-code"
fail=0
shopt -s nullglob
for f in "$data"/bad/*.rs; do
  if "$check" "$f" >/dev/null 2>&1; then echo "FAIL (expected fail): ${f#"$here"/}"; fail=1
  else echo "ok   bad:  ${f#"$here"/}"; fi
done
for f in "$data"/good/*.rs; do
  if "$check" "$f" >/dev/null 2>&1; then echo "ok   good: ${f#"$here"/}"
  else echo "FAIL (expected pass): ${f#"$here"/}"; "$check" "$f" || true; fail=1; fi
done
exit "$fail"
