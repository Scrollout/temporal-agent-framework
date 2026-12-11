#!/usr/bin/env bash
# Test the prod gating of tools/promote.sh (T179): `promote.sh prod` copies the digests of the test
# overlays into the prod overlays only if the `evals-gate-test` job passed for that digest set, and a
# `verify-weekly` job passed on main, on the gate commit or an ancestor, at most 7 days ago (spec 002 FR-023, T059).
# dev: `promote.sh dev` writes the CI run digests and prints the verify:runtime command (spec 002 T057).
# Offline: a copy of the repository files in a temp Git repository and a fake `gh` on PATH.
# Usage: tools/checks/test-promote.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

overlays=(
  services/control-api/deploy/overlays/{dev,test,prod}/kustomization.yaml
  services/agent-runtime/deploy/overlays/{dev,test,prod}/kustomization.yaml
  services/credential-broker/deploy/overlays/{dev,test,prod}/kustomization.yaml
  apps/ui/deploy/overlays/{dev,test,prod}/kustomization.yaml
  deploy/environments/{dev,test}/agents/kustomization.yaml
)
prod_files=(
  services/control-api/deploy/overlays/prod/kustomization.yaml
  services/agent-runtime/deploy/overlays/prod/kustomization.yaml
  services/credential-broker/deploy/overlays/prod/kustomization.yaml
  apps/ui/deploy/overlays/prod/kustomization.yaml
)

# Fake gh: `repo view`; `run list` (evals-test.yml: $FAKE_GH/runs.json; verify-weekly.yml: weekly-runs.json);
# `api .../runs/<id>/jobs` (jobs-<id>.json); `run download -D <dir>` (copies image-digests.json).
mkdir -p "$tmp/bin"
cat > "$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
case "$1 $2" in
  "repo view") echo "owner/repo" ;;
  "run list")
    case " $* " in
      *" verify-weekly.yml "*) cat "$FAKE_GH/weekly-runs.json" 2>/dev/null || echo "[]" ;;
      *) cat "$FAKE_GH/runs.json" ;;
    esac ;;
  "run download")
    dir=""; prev=""
    for a in "$@"; do [ "$prev" = "-D" ] && dir="$a"; prev="$a"; done
    cp "$FAKE_GH/image-digests.json" "$dir/image-digests.json" ;;
  api*) id="$(sed -E 's#.*/runs/([0-9]+)/jobs.*#\1#' <<<"$2")"; cat "$FAKE_GH/jobs-$id.json" ;;
  *) echo "fake gh: unexpected: $*" >&2; exit 3 ;;
esac
SH
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH" FAKE_GH="$tmp/gh"

fail=0
ok() { echo "ok   $1"; }
bad() { echo "FAIL $1"; fail=1; }

# A fresh repository: the real overlays at commit $gate_sha.
setup() {
  rm -rf "$tmp/repo" "$tmp/gh"; mkdir -p "$tmp/repo/tools" "$tmp/gh"
  cp "$root/tools/promote.sh" "$tmp/repo/tools/"
  for f in "${overlays[@]}"; do mkdir -p "$tmp/repo/$(dirname "$f")"; cp "$root/$f" "$tmp/repo/$f"; done
  git -C "$tmp/repo" init -q
  git -C "$tmp/repo" -c user.name=t -c user.email=t@t add -A
  git -C "$tmp/repo" -c user.name=t -c user.email=t@t commit -qm gate
  gate_sha="$(git -C "$tmp/repo" rev-parse HEAD)"
}
runs() { echo "[{\"databaseId\": 11, \"headSha\": \"$1\"}]" > "$FAKE_GH/runs.json"; }
jobs() { echo "{\"jobs\": [{\"name\": \"evals-gate-test\", \"conclusion\": \"$1\"}]}" > "$FAKE_GH/jobs-11.json"; }
# weekly <sha> <job conclusion> <days ago> [branch]: one successful verify-weekly run (id 21) and its job.
weekly() {
  echo "[{\"databaseId\": 21, \"headSha\": \"$1\", \"headBranch\": \"${4:-main}\", \"conclusion\": \"success\"}]" \
    > "$FAKE_GH/weekly-runs.json"
  echo "{\"jobs\": [{\"name\": \"verify-weekly\", \"conclusion\": \"$2\",
    \"completed_at\": \"$(date -u -d "-$3 days" +%Y-%m-%dT%H:%M:%SZ)\"}]}" > "$FAKE_GH/jobs-21.json"
}
promote() { rc=0; "$tmp/repo/tools/promote.sh" "$@" > "$tmp/out" 2>&1 || rc=$?; }
prod_unchanged() { git -C "$tmp/repo" diff --quiet -- "${prod_files[@]}"; }

# 1. prod takes no CI run: the digests come from the test overlays only.
setup; runs "$gate_sha"; jobs success; promote prod 12345
if [ "$rc" -eq 2 ] && prod_unchanged; then ok "prod with a CI run id is refused"; else bad "prod with a CI run id: rc=$rc"; fi

# 2. No successful evals-test run.
setup; echo "[]" > "$FAKE_GH/runs.json"; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no .evals-gate-test. job" "$tmp/out"; then ok "no gate run: refused"; else bad "no gate run: rc=$rc"; cat "$tmp/out"; fi

# 3. The workflow succeeded, but the gate job was skipped (e.g. a push to an untracked branch).
setup; runs "$gate_sha"; jobs skipped; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no .evals-gate-test. job" "$tmp/out"; then ok "skipped gate job: refused"; else bad "skipped gate job: rc=$rc"; cat "$tmp/out"; fi

# 4. The gate passed for another digest set: the test overlays changed after the gate commit.
setup; runs "$gate_sha"; jobs success
sed -i -E "0,/digest: sha256:[0-9a-f]{64}/s//digest: sha256:$(printf 'e%.0s' {1..64})/" \
  "$tmp/repo/services/control-api/deploy/overlays/test/kustomization.yaml"
promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no .evals-gate-test. job" "$tmp/out"; then ok "other digest set: refused"; else bad "other digest set: rc=$rc"; cat "$tmp/out"; fi

# 5. A placeholder in a test overlay is never promoted.
setup; cp "$root/services/control-api/deploy/overlays/prod/kustomization.yaml" \
  "$tmp/repo/services/control-api/deploy/overlays/test/kustomization.yaml"
git -C "$tmp/repo" -c user.name=t -c user.email=t@t commit -qam placeholder
runs "$(git -C "$tmp/repo" rev-parse HEAD)"; jobs success; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "pin placeholders" "$tmp/out"; then ok "placeholder in test: refused"; else bad "placeholder in test: rc=$rc"; cat "$tmp/out"; fi

# 6. The gate passed for this digest set, and the weekly run passed on the gate commit: prod gets exactly the test digests.
setup; runs "$gate_sha"; jobs success; weekly "$gate_sha" success 1; promote prod
if [ "$rc" -ne 0 ]; then bad "passed gate: rc=$rc"; cat "$tmp/out"
else
  ok "passed gate: promoted"
  for f in "${prod_files[@]}"; do
    t="${f/overlays\/prod/overlays/test}"
    want="$(grep -E 'newName: |digest: |AGENT_RUNTIME_SANDBOX_IMAGE=' "$tmp/repo/$t")"
    got="$(grep -E 'newName: |digest: |AGENT_RUNTIME_SANDBOX_IMAGE=' "$tmp/repo/$f")"
    if [ "$want" = "$got" ]; then ok "  same pins as test: $f"; else bad "  pins differ: $f"; diff <(echo "$want") <(echo "$got") || true; fi
    if grep -qE 'registry\.invalid|sha256:0{64}' "$tmp/repo/$f"; then bad "  placeholder left: $f"; fi
  done
  if grep -q "$gate_sha" "$tmp/out"; then ok "  evidence printed (gate commit)"; else bad "  no evidence in the output"; fi
  if grep -q "verify-weekly run 21" "$tmp/out"; then ok "  evidence printed (weekly run)"; else bad "  no weekly evidence in the output"; fi
fi

# 8. The gate passed, but no verify-weekly run passed (FR-023): refused, no bypass.
setup; runs "$gate_sha"; jobs success; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no passed .verify-weekly." "$tmp/out"; then ok "no weekly run: refused"; else bad "no weekly run: rc=$rc"; cat "$tmp/out"; fi

# 9. The weekly run ended more than 7 days ago.
setup; runs "$gate_sha"; jobs success; weekly "$gate_sha" success 8; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no passed .verify-weekly." "$tmp/out"; then ok "weekly run older than 7 days: refused"; else bad "weekly run older than 7 days: rc=$rc"; cat "$tmp/out"; fi

# 10. The weekly workflow succeeded, but its job did not pass (e.g. skipped).
setup; runs "$gate_sha"; jobs success; weekly "$gate_sha" skipped 1; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no passed .verify-weekly." "$tmp/out"; then ok "weekly job not passed: refused"; else bad "weekly job not passed: rc=$rc"; cat "$tmp/out"; fi

# 11. The weekly run is on a commit that is not the gate commit or an ancestor of it (a later commit).
setup
git -C "$tmp/repo" checkout -qb side
git -C "$tmp/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m side
side_sha="$(git -C "$tmp/repo" rev-parse HEAD)"
git -C "$tmp/repo" checkout -q -
runs "$gate_sha"; jobs success; weekly "$side_sha" success 1; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no passed .verify-weekly." "$tmp/out"; then ok "weekly run on a later commit: refused"; else bad "weekly run on a later commit: rc=$rc"; cat "$tmp/out"; fi

# 12. The weekly run is on another branch than main.
setup; runs "$gate_sha"; jobs success; weekly "$gate_sha" success 1 feature; promote prod
if [ "$rc" -eq 1 ] && prod_unchanged && grep -q "no passed .verify-weekly." "$tmp/out"; then ok "weekly run on another branch: refused"; else bad "weekly run on another branch: rc=$rc"; cat "$tmp/out"; fi

# 13. The weekly run is on an ancestor of the gate commit, 6 days ago: promoted.
setup; weekly_sha="$gate_sha"
git -C "$tmp/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m after-weekly
runs "$(git -C "$tmp/repo" rev-parse HEAD)"; jobs success; weekly "$weekly_sha" success 6; promote prod
if [ "$rc" -eq 0 ] && ! prod_unchanged && grep -q "$weekly_sha" "$tmp/out"; then ok "weekly run on an ancestor: promoted"; else bad "weekly run on an ancestor: rc=$rc"; cat "$tmp/out"; fi

# 14. dev: the digests of the CI run go to the dev overlays; the dev runtime checks are printed (T057).
hex() { printf "$1%.0s" {1..64}; }
digests() { # the image-digests artifact of the fake CI run
  cat > "$FAKE_GH/image-digests.json" <<JSON
{"control-api": "ghcr.io/o/control-api@sha256:$(hex a)", "agent-runtime": "ghcr.io/o/agent-runtime@sha256:$(hex b)",
 "credential-broker": "ghcr.io/o/credential-broker@sha256:$(hex c)", "ui": "ghcr.io/o/ui@sha256:$(hex d)",
 "mock-model": "ghcr.io/o/mock-model@sha256:$(hex e)", "agent-runner": "ghcr.io/o/agent-runner@sha256:$(hex f)"}
JSON
}
setup; digests; promote dev 12345
if [ "$rc" -eq 0 ] && grep -q "sha256:$(hex a)" "$tmp/repo/services/control-api/deploy/overlays/dev/kustomization.yaml"; then
  ok "dev: CI run digests written"
else bad "dev: rc=$rc"; cat "$tmp/out"; fi
if grep -qF "task verify:runtime -- --context k3s-apps --environment dev" "$tmp/out"; then
  ok "dev: verify:runtime command printed"
else bad "dev: no verify:runtime command in the output"; cat "$tmp/out"; fi

# 15. test: no dev command printed.
setup; digests; promote test 12345
if [ "$rc" -eq 0 ] && ! grep -q "verify:runtime -- --context k3s-apps" "$tmp/out"; then ok "test: no dev command printed"; else bad "test: rc=$rc"; cat "$tmp/out"; fi

# 7. dev and test still need a CI run id.
setup; promote test
if [ "$rc" -ne 0 ]; then ok "test without a CI run id is refused"; else bad "test without a CI run id: rc=0"; fi

[ "$fail" -eq 0 ] && echo "test-promote: ok"
exit "$fail"
