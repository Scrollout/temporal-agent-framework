#!/usr/bin/env bash
# Test tools/checks/ci-changes.sh (T201): only a diff of overlay pins may skip the CI build and test jobs.
# Offline: a temp Git repository; no network.
# Usage: tools/checks/test-ci-changes.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
check="$here/ci-changes.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

git -C "$tmp" init -q
git -C "$tmp" config user.email ci@example.invalid
git -C "$tmp" config user.name ci
commit() { # commit <file>...: change each file, commit, print the commit hash
  local f
  for f in "$@"; do mkdir -p "$tmp/$(dirname "$f")"; echo "$RANDOM" >> "$tmp/$f"; done
  git -C "$tmp" add -A && git -C "$tmp" commit -q -m change && git -C "$tmp" rev-parse HEAD
}
pins() { # pins <file>...: change only image pins in each file (as tools/promote.sh does), commit
  local f h
  for f in "$@"; do
    mkdir -p "$tmp/$(dirname "$f")"
    h="$(printf '%064x' "$RANDOM$RANDOM")"
    { echo "    digest: sha256:$h"; echo "      - AGENT_RUNTIME_SANDBOX_IMAGE=ghcr.io/o/agent-runner@sha256:$h"; } >> "$tmp/$f"
  done
  git -C "$tmp" add -A && git -C "$tmp" commit -q -m pins && git -C "$tmp" rev-parse HEAD
}

fail=0
expect() { # expect <true|false> <name> <args>...
  local want="$1" name="$2" got; shift 2
  got="$(cd "$tmp" && "$check" "$@")" || { echo "FAIL (exit $?): $name"; fail=1; return; }
  if [ "$got" = "code=$want" ]; then echo "ok   $name"; else echo "FAIL (want code=$want, got $got): $name"; fail=1; fi
}

c0="$(commit services/control-api/src/main.rs)"
c_pins="$(pins services/control-api/deploy/overlays/test/kustomization.yaml \
  services/agent-runtime/deploy/overlays/dev/kustomization.yaml \
  apps/ui/deploy/overlays/test/kustomization.yaml \
  deploy/environments/test/agents/kustomization.yaml)"
c_code="$(commit services/agent-runtime/src/lib.rs)"
c_mixed="$(commit services/control-api/deploy/overlays/test/kustomization.yaml apps/ui/src/main.ts)"
c_base="$(commit services/control-api/deploy/base/deployment.yaml)"
c_env="$(commit deploy/environments/test/network/access.yaml)"
c_wf="$(commit .github/workflows/ci.yml)"
c_pins2="$(pins services/credential-broker/deploy/overlays/prod/kustomization.yaml)"
c_cfg="$(commit services/control-api/deploy/overlays/test/kustomization.yaml)"
c_empty="$(git -C "$tmp" commit -q --allow-empty -m empty && git -C "$tmp" rev-parse HEAD)"

expect false "promotion commit (overlay pins only), base run success" "$c0" "$c_pins" success
expect true  "promotion commit, base run cancelled (its digests are lost)" "$c0" "$c_pins" cancelled
expect true  "promotion commit, base run still in progress" "$c0" "$c_pins" ""
expect true  "promotion commit, base run failed" "$c0" "$c_pins" failure
expect false "promotion commit, no base-run argument (pull request)" "$c0" "$c_pins"
expect true  "code change" "$c_pins" "$c_code" success
expect true  "code plus overlays in one push" "$c_code" "$c_mixed" success
expect true  "overlays then code in one push (range of commits)" "$c0" "$c_code" success
expect true  "base manifests change" "$c_mixed" "$c_base" success
expect true  "network overlay of an environment (not agents/)" "$c_base" "$c_env" success
expect true  "workflow change" "$c_env" "$c_wf" success
expect false "prod pins only" "$c_wf" "$c_pins2" success
expect true  "overlay configuration value, not a pin" "$c_pins2" "$c_cfg" success
expect true  "empty diff" "$c_cfg" "$c_empty" success
expect true  "new branch (zero base)" 0000000000000000000000000000000000000000 "$c_pins" success
expect true  "empty base" "" "$c_pins" success
expect true  "unknown base (force push)" 1234567890abcdef1234567890abcdef12345678 "$c_pins" success
exit "$fail"
