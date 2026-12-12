#!/usr/bin/env bash
# Test tools/checks/ci-changes.sh (T201): only a diff of overlay pins may skip the CI build and test jobs.
# The `verify` output (spec 002, T013): only a change to a model, a seeded defect, a conformance test, the
# verification tool, its pins, a code path of the coverage list, or a conformance driver input (T093) runs the
# formal checks.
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
expect() { # expect <code: true|false> <verify: true|false> <name> <args>...
  local want_code="$1" want_verify="$2" name="$3" got want; shift 3
  want="$(printf 'code=%s\nverify=%s' "$want_code" "$want_verify")"
  got="$(cd "$tmp" && "$check" "$@")" || { echo "FAIL (exit $?): $name"; fail=1; return; }
  if [ "$got" = "$want" ]; then echo "ok   $name"; else echo "FAIL (want ${want//$'\n'/ }, got ${got//$'\n'/ }): $name"; fail=1; fi
}

# The coverage list names code paths: a file and a directory (each on its own `- ` line).
mkdir -p "$tmp/tools/verification"
cat >"$tmp/tools/verification/properties.yaml" <<'YAML'
checks: []
properties:
  - id: P-RUN-01
    code:
      - services/control-api/queries/runs/set_final_state.sql   # a file
      - "services/credential-broker/internal/tokens/"
    levels: [pr, weekly]
YAML
# A conformance driver that reads files outside tests/conformance/ (include_str! and #[path]), relative to itself.
mkdir -p "$tmp/services/control-api/tests/conformance"
cat >"$tmp/services/control-api/tests/conformance/run_store.rs" <<'RS'
const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const QUERY: &str = include_str!(
    "../../queries/runs/stale_running.sql"
);
#[path = "../support/fakes.rs"]
mod fakes;
RS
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
c_tool="$(commit tools/verification/run_check.py)"
c_model="$(commit services/control-api/verification/run_store.qnt)"
c_conf="$(commit services/credential-broker/tests/conformance/run_tokens.rs)"
c_listed="$(commit services/control-api/queries/runs/set_final_state.sql)"
c_listed_dir="$(commit services/credential-broker/internal/tokens/validate.rs)"
c_unlisted="$(commit services/control-api/queries/runs/get.sql)"
c_prefix="$(commit services/control-api/queries/runs/set_final_state.sql.bak)"
c_pins3="$(pins services/control-api/deploy/overlays/dev/kustomization.yaml)"
c_other_tests="$(commit services/control-api/tests/integration/store.rs)"
c_test_sql="$(commit services/control-api/tests/integration/sql/create_database.sql)"
c_other_sql="$(commit services/control-api/tests/integration/sql/count_runs.sql)"
c_included_query="$(commit services/control-api/queries/runs/stale_running.sql)"
c_support="$(commit services/control-api/tests/support/fakes.rs)"
c_other_support="$(commit services/agent-runtime/tests/support/span_capture.rs)"
c_taskfile="$(commit services/agent-runtime/Taskfile.yml)"
c_lock="$(commit services/credential-broker/Cargo.lock)"
c_manifest="$(commit services/control-api/Cargo.toml)"
c_lib_taskfile="$(commit libs/telemetry/Taskfile.yml)"
c_lib_lock="$(commit libs/telemetry/Cargo.lock)"
c_with_pg="$(commit tools/with-postgres.sh)"
c_root_taskfile="$(commit Taskfile.yml)"
c_runner_lock="$(commit services/agent-runtime/runner/package-lock.json)"

expect false false "promotion commit (overlay pins only), base run success" "$c0" "$c_pins" success
expect true  true  "promotion commit, base run cancelled (its digests are lost)" "$c0" "$c_pins" cancelled
expect true  true  "promotion commit, base run still in progress" "$c0" "$c_pins" ""
expect true  true  "promotion commit, base run failed" "$c0" "$c_pins" failure
expect false false "promotion commit, no base-run argument (pull request)" "$c0" "$c_pins"
expect true  false "code change" "$c_pins" "$c_code" success
expect true  false "code plus overlays in one push" "$c_code" "$c_mixed" success
expect true  false "overlays then code in one push (range of commits)" "$c0" "$c_code" success
expect true  false "base manifests change" "$c_mixed" "$c_base" success
expect true  false "network overlay of an environment (not agents/)" "$c_base" "$c_env" success
expect true  true  "workflow change" "$c_env" "$c_wf" success
expect false false "prod pins only" "$c_wf" "$c_pins2" success
expect true  false "overlay configuration value, not a pin" "$c_pins2" "$c_cfg" success
expect true  true  "empty diff" "$c_cfg" "$c_empty" success
expect true  true  "new branch (zero base)" 0000000000000000000000000000000000000000 "$c_pins" success
expect true  true  "empty base" "" "$c_pins" success
expect true  true  "unknown base (force push)" 1234567890abcdef1234567890abcdef12345678 "$c_pins" success
expect true  true  "verification tool change" "$c_empty" "$c_tool" success
expect true  true  "model in a slice" "$c_tool" "$c_model"
expect true  true  "conformance test in a slice" "$c_model" "$c_conf"
expect true  true  "code file of the coverage list" "$c_conf" "$c_listed" success
expect true  true  "file in a code directory of the coverage list" "$c_listed" "$c_listed_dir"
expect true  false "code file not in the coverage list" "$c_listed_dir" "$c_unlisted" success
expect true  false "path with a listed path as prefix, not below it" "$c_unlisted" "$c_prefix"
expect false false "overlay pins only (no verification change)" "$c_prefix" "$c_pins3" success
expect true  false "other tests of a slice (not conformance)" "$c_pins3" "$c_other_tests"
expect true  true  "range with one listed file among others" "$c_conf" "$c_other_tests" success
# T093 (FR-011): the inputs of the conformance drivers and of the slice check tasks.
expect true  true  "test SQL that a conformance driver includes" "$c_other_tests" "$c_test_sql"
expect true  false "test SQL that no conformance driver includes" "$c_test_sql" "$c_other_sql"
expect true  true  "query file that a conformance driver includes (not in the coverage list)" "$c_other_sql" "$c_included_query"
expect true  true  "module that a conformance driver includes with #[path]" "$c_included_query" "$c_support"
expect true  false "test support file that no conformance driver includes" "$c_support" "$c_other_support"
expect true  true  "slice Taskfile (conformance and kani tasks)" "$c_other_support" "$c_taskfile"
expect true  true  "slice Cargo.lock" "$c_taskfile" "$c_lock"
expect true  true  "slice Cargo.toml (conformance test target, kani cfg)" "$c_lock" "$c_manifest"
expect true  true  "library Taskfile (kani and exhaustive tasks)" "$c_manifest" "$c_lib_taskfile"
expect true  true  "library Cargo.lock" "$c_lib_taskfile" "$c_lib_lock"
expect true  true  "tools/with-postgres.sh (the conformance database)" "$c_lib_lock" "$c_with_pg"
expect true  false "root Taskfile" "$c_with_pg" "$c_root_taskfile"
expect true  false "npm lockfile of a slice part (not Rust)" "$c_root_taskfile" "$c_runner_lock"
exit "$fail"
