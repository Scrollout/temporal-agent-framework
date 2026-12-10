#!/usr/bin/env bash
# Test the prod gating of tools/promote.sh (T179): `promote.sh prod` copies the digests of the test
# overlays into the prod overlays only if the `evals-gate-test` job passed for that digest set.
# Offline: a copy of the repository files in a temp Git repository and a fake `gh` on PATH.
# Usage: tools/checks/test-promote.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

overlays=(
  services/control-api/deploy/overlays/{test,prod}/kustomization.yaml
  services/agent-runtime/deploy/overlays/{test,prod}/kustomization.yaml
  services/credential-broker/deploy/overlays/{test,prod}/kustomization.yaml
  apps/ui/deploy/overlays/{test,prod}/kustomization.yaml
  deploy/environments/test/agents/kustomization.yaml
)
prod_files=(
  services/control-api/deploy/overlays/prod/kustomization.yaml
  services/agent-runtime/deploy/overlays/prod/kustomization.yaml
  services/credential-broker/deploy/overlays/prod/kustomization.yaml
  apps/ui/deploy/overlays/prod/kustomization.yaml
)

# Fake gh: `repo view`, `run list` (from $FAKE_GH/runs.json), `api .../runs/<id>/jobs` (jobs-<id>.json).
mkdir -p "$tmp/bin"
cat > "$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
case "$1 $2" in
  "repo view") echo "owner/repo" ;;
  "run list") cat "$FAKE_GH/runs.json" ;;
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

# 6. The gate passed for this digest set: prod gets exactly the test digests.
setup; runs "$gate_sha"; jobs success; promote prod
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
fi

# 7. dev and test still need a CI run id.
setup; promote test
if [ "$rc" -ne 0 ]; then ok "test without a CI run id is refused"; else bad "test without a CI run id: rc=0"; fi

[ "$fail" -eq 0 ] && echo "test-promote: ok"
exit "$fail"
